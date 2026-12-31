use std::io::{ErrorKind, Read};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use serialport::{SerialPort, SerialPortType};
use tokio::sync::{broadcast, watch};

use crate::config::Config;
use crate::protocol::{
    PD_KIND_CONNECT, PD_KIND_DISCONNECT, TRIGGER_KIND_FIXED, TRIGGER_KIND_PPS, TRIGGER_STATE_ERROR,
    TRIGGER_STATE_IDLE, TRIGGER_STATE_OPENING, TRIGGER_STATE_READY, TRIGGER_STATE_REQUESTED,
    TriggerPdoInfo, TriggerPdoList, TriggerStateInfo,
};
use crate::server::Hub;

#[derive(Clone, Debug)]
pub enum TriggerCommand {
    Enter {
        kind: u8,
        emarker: u8,
        sink: u8,
    },
    ReadPdo,
    Request {
        index: u8,
        voltage_mv: u16,
        current_ma: u16,
    },
    Close,
    Raw(String),
    SetConfig {
        kind: u8,
        emarker: u8,
        sink: u8,
    },
}

pub fn parse_command(payload: &[u8]) -> Result<TriggerCommand, String> {
    let Some(op) = payload.first().copied() else {
        return Err("触发命令为空".to_string());
    };
    match op {
        0 => {
            if payload.len() < 4 {
                return Err("进入诱骗参数不完整".to_string());
            }
            Ok(TriggerCommand::Enter {
                kind: payload[1],
                emarker: payload[2],
                sink: payload[3],
            })
        }
        1 => Ok(TriggerCommand::ReadPdo),
        2 => {
            if payload.len() < 6 {
                return Err("请求 PDO 参数不完整".to_string());
            }
            Ok(TriggerCommand::Request {
                index: payload[1],
                voltage_mv: u16::from_le_bytes([payload[2], payload[3]]),
                current_ma: u16::from_le_bytes([payload[4], payload[5]]),
            })
        }
        3 => Ok(TriggerCommand::Close),
        4 => {
            let text = String::from_utf8_lossy(&payload[1..]).trim().to_string();
            if text.is_empty() || text.len() > 120 || text.contains('\n') || text.contains('\r') {
                return Err("命令内容不合法".to_string());
            }
            Ok(TriggerCommand::Raw(text))
        }
        5 => {
            if payload.len() < 4 {
                return Err("诱骗配置不完整".to_string());
            }
            Ok(TriggerCommand::SetConfig {
                kind: payload[1],
                emarker: payload[2],
                sink: payload[3],
            })
        }
        _ => Err(format!("未知触发命令 {op}")),
    }
}

pub fn run(
    cfg: Arc<Config>,
    hub: Arc<Hub>,
    rx: std::sync::mpsc::Receiver<TriggerCommand>,
    shutdown: watch::Receiver<bool>,
) {
    let mut port: Option<Box<dyn SerialPort>> = None;
    let mut line_buffer: Vec<u8> = Vec::new();
    let mut pdos: Vec<TriggerPdoInfo> = Vec::new();
    let mut auto_pdo = false;
    hub.set_trigger_state(TriggerStateInfo {
        state: TRIGGER_STATE_IDLE,
        text: "PD 诱骗未启动".to_string(),
    });
    loop {
        if *shutdown.borrow() {
            if let Some(mut active) = port.take()
                && let Err(error) = write_line(active.as_mut(), "pdm close")
            {
                tracing::warn!("关闭 PD 失败：{error}");
            }
            return;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(command) => {
                let opening = port.is_none() && matches!(command, TriggerCommand::Enter { .. });
                if matches!(
                    command,
                    TriggerCommand::Enter { .. } | TriggerCommand::Close
                ) {
                    line_buffer.clear();
                }
                if let Err(error) =
                    handle_command(&cfg, &hub, &mut port, command, &mut pdos, &mut auto_pdo)
                {
                    if opening
                        && let Some(mut active) = port.take()
                        && let Err(close_error) = close_pd(active.as_mut(), &hub)
                    {
                        hub.push_trigger_log(close_error);
                    }
                    hub.set_trigger_state(TriggerStateInfo {
                        state: TRIGGER_STATE_ERROR,
                        text: error.clone(),
                    });
                    hub.push_trigger_log(error);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let Some(active) = port.as_mut() else {
            continue;
        };
        let mut buffer = [0u8; 512];
        match active.read(&mut buffer) {
            Ok(0) => {}
            Ok(count) => {
                line_buffer.extend_from_slice(&buffer[..count]);
                if line_buffer.len() > 16_384 {
                    line_buffer.clear();
                    hub.push_trigger_log("串口返回内容过长，已丢弃缓冲".to_string());
                }
                while let Some(pos) = line_buffer.iter().position(|byte| *byte == b'\n') {
                    let line = line_buffer.drain(..=pos).collect::<Vec<_>>();
                    let text = String::from_utf8_lossy(line.strip_suffix(b"\n").unwrap_or(&line))
                        .trim_end_matches('\r')
                        .to_string();
                    handle_line(&hub, active, &text, &mut pdos, &mut auto_pdo);
                }
            }
            Err(error) if error.kind() == ErrorKind::TimedOut => {}
            Err(error) => {
                hub.set_trigger_state(TriggerStateInfo {
                    state: TRIGGER_STATE_ERROR,
                    text: format!("串口读取失败：{error}"),
                });
                port = None;
                line_buffer.clear();
            }
        }
    }
}

fn handle_command(
    cfg: &Config,
    hub: &Hub,
    port: &mut Option<Box<dyn SerialPort>>,
    command: TriggerCommand,
    pdos: &mut Vec<TriggerPdoInfo>,
    auto_pdo: &mut bool,
) -> Result<(), String> {
    match command {
        TriggerCommand::Enter {
            kind,
            emarker,
            sink,
        } => {
            if port.is_none() {
                let name = find_port(cfg)?;
                let opened = serialport::new(&name, 115200)
                    .timeout(Duration::from_millis(1000))
                    .open()
                    .map_err(|error| format!("串口 {name} 打开失败：{error}"))?;
                hub.push_trigger_log(format!("已打开 {name}"));
                *port = Some(opened);
            }
            let active = port.as_mut().ok_or_else(|| "串口没有打开".to_string())?;
            hub.set_trigger_state(TriggerStateInfo {
                state: TRIGGER_STATE_OPENING,
                text: "正在进入 PD 诱骗".to_string(),
            });
            write_line(active.as_mut(), "pdm open")?;
            std::thread::sleep(Duration::from_millis(500));
            write_line(
                active.as_mut(),
                &format!("pdm set type={kind},em={emarker},sink={sink}"),
            )?;
            std::thread::sleep(Duration::from_millis(500));
            write_line(active.as_mut(), "entry pd")?;
            pdos.clear();
            hub.publish_trigger_pdos(TriggerPdoList { pdos: Vec::new() });
            *auto_pdo = false;
            hub.push_trigger_log(format!(
                "进入 PD 诱骗：type={kind}, em={emarker}, sink={sink}"
            ));
        }
        TriggerCommand::ReadPdo => {
            let active = port
                .as_mut()
                .ok_or_else(|| "请先进入 PD 诱骗".to_string())?;
            pdos.clear();
            hub.publish_trigger_pdos(TriggerPdoList { pdos: Vec::new() });
            write_line(active.as_mut(), "pd pdo")?;
            hub.push_trigger_log("读取 Source Capabilities".to_string());
        }
        TriggerCommand::Request {
            index,
            voltage_mv,
            current_ma,
        } => {
            let active = port
                .as_mut()
                .ok_or_else(|| "请先进入 PD 诱骗".to_string())?;
            let command = if voltage_mv > 0 && current_ma > 0 {
                format!("pd req={index},volt={voltage_mv},cur={current_ma}")
            } else if current_ma > 0 {
                format!("pd req={index},cur={current_ma}")
            } else if voltage_mv > 0 {
                format!("pd req={index},volt={voltage_mv}")
            } else {
                format!("pd req={index}")
            };
            write_line(active.as_mut(), &command)?;
            hub.set_trigger_state(TriggerStateInfo {
                state: TRIGGER_STATE_REQUESTED,
                text: format!("已请求 PDO #{index}"),
            });
            hub.push_trigger_log(command);
        }
        TriggerCommand::Close => {
            let result = match port.take() {
                Some(mut active) => close_pd(active.as_mut(), hub),
                None => return Ok(()),
            };
            pdos.clear();
            hub.publish_trigger_pdos(TriggerPdoList { pdos: Vec::new() });
            let text = match result? {
                ExitEvidence::Confirmed => "已退出 PD 诱骗",
                ExitEvidence::LinkDown => "PD 已断开，串口未回执",
            };
            hub.set_trigger_state(TriggerStateInfo {
                state: TRIGGER_STATE_IDLE,
                text: text.into(),
            });
            hub.push_trigger_log(text.into());
        }
        TriggerCommand::Raw(text) => {
            let active = port
                .as_mut()
                .ok_or_else(|| "请先进入 PD 诱骗".to_string())?;
            write_line(active.as_mut(), &text)?;
            hub.push_trigger_log(format!("> {text}"));
        }
        TriggerCommand::SetConfig {
            kind,
            emarker,
            sink,
        } => {
            let active = port
                .as_mut()
                .ok_or_else(|| "请先进入 PD 诱骗".to_string())?;
            write_line(
                active.as_mut(),
                &format!("pdm set type={kind},em={emarker},sink={sink}"),
            )?;
            hub.push_trigger_log(format!(
                "设置诱骗参数：type={kind}, em={emarker}, sink={sink}"
            ));
        }
    }
    Ok(())
}

fn handle_line(
    hub: &Hub,
    port: &mut Box<dyn SerialPort>,
    text: &str,
    pdos: &mut Vec<TriggerPdoInfo>,
    auto_pdo: &mut bool,
) {
    if text.is_empty() {
        return;
    }
    if text.starts_with("pdo:") {
        return;
    }
    if !text.is_ascii() {
        return;
    }
    hub.push_trigger_log(text.to_string());
    if text.starts_with("max power") {
        pdos.clear();
        hub.publish_trigger_pdos(TriggerPdoList { pdos: Vec::new() });
        return;
    }
    if let Some(pdo) = parse_pdo(text, (pdos.len() + 1) as u8) {
        pdos.push(pdo);
        hub.publish_trigger_pdos(TriggerPdoList { pdos: pdos.clone() });
        return;
    }
    if text.starts_with("ready:") {
        hub.set_trigger_state(TriggerStateInfo {
            state: TRIGGER_STATE_READY,
            text: "PD 诱骗已就绪".to_string(),
        });
        if !*auto_pdo {
            *auto_pdo = true;
            let _ = write_line(port.as_mut(), "pd pdo");
        }
    }
}

fn find_port(cfg: &Config) -> Result<String, String> {
    let ports = serialport::available_ports().map_err(|error| format!("枚举串口失败：{error}"))?;
    for port in ports {
        if let SerialPortType::UsbPort(info) = port.port_type
            && info.vid == km003c_lib::device::VID
            && info.pid == km003c_lib::device::PID
            && cfg
                .serial
                .as_ref()
                .is_none_or(|serial| info.serial_number.as_ref() == Some(serial))
        {
            return Ok(port.port_name);
        }
    }
    Err("未找到对应的 KM003C 串口".to_string())
}

fn write_line(port: &mut dyn SerialPort, line: &str) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(line.len() + 2);
    bytes.extend_from_slice(line.as_bytes());
    bytes.extend_from_slice(b"\r\n");
    port.write_all(&bytes)
        .map_err(|error| format!("串口写入失败：{error}"))?;
    port.flush()
        .map_err(|error| format!("串口刷新失败：{error}"))
}

#[derive(Debug, PartialEq, Eq)]
enum ExitEvidence {
    Confirmed,
    LinkDown,
}

#[derive(Default)]
struct ExitReply {
    pending: Vec<u8>,
    detached_at: Option<u32>,
}

impl ExitReply {
    fn event(&mut self, kind: u8, t_ms: u32) {
        match kind {
            PD_KIND_CONNECT => self.detached_at = None,
            PD_KIND_DISCONNECT => self.detached_at = Some(t_ms),
            _ => {}
        }
    }

    fn link_down(&self, t_ms: u32, mv: u16) -> bool {
        self.detached_at.is_some_and(|when| t_ms > when && mv < 500)
    }

    fn accepted(line: &str) -> bool {
        line.eq_ignore_ascii_case("ok") || line.eq_ignore_ascii_case("pdm mode exit")
    }

    fn consume(&mut self, bytes: &[u8], mut log: impl FnMut(&str)) -> bool {
        for &byte in bytes {
            if !matches!(byte, b'\r' | b'\n') {
                if self.pending.len() < 512 {
                    self.pending.push(byte);
                }
                continue;
            }
            let text = String::from_utf8_lossy(&self.pending);
            let line = text.trim();
            if !line.is_empty() {
                log(line);
            }
            let done = Self::accepted(line);
            self.pending.clear();
            if done {
                return true;
            }
        }
        false
    }
}

fn close_pd(port: &mut dyn SerialPort, hub: &Hub) -> Result<ExitEvidence, String> {
    let cleared = port.clear(serialport::ClearBuffer::Input);
    let mut events = hub.pd_events.subscribe();
    let mut status = hub.pd_status.subscribe();
    write_line(port, "pdm close")?;
    hub.push_trigger_log("> pdm close".into());
    if let Err(error) = &cleared {
        hub.push_trigger_log(format!("清理串口缓冲失败：{error}"));
    }
    port.set_timeout(Duration::from_millis(80))
        .map_err(|e| format!("设置退出超时失败：{e}"))?;
    let deadline = Instant::now() + Duration::from_millis(1800);
    let mut reply = ExitReply::default();
    let mut buf = [0u8; 256];
    let mut last_voltage = None;
    while Instant::now() < deadline {
        match port.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let ack =
                    reply.consume(&buf[..n], |line| hub.push_trigger_log(format!("< {line}")));
                if ack && cleared.is_ok() {
                    return Ok(ExitEvidence::Confirmed);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) => return Err(format!("退出回执读取失败：{e}")),
        }
        loop {
            match events.try_recv() {
                Ok(batch) => {
                    for event in &batch.records {
                        reply.event(event.kind, event.t_ms);
                    }
                }
                Err(broadcast::error::TryRecvError::Lagged(_)) => reply.detached_at = None,
                Err(_) => break,
            }
        }
        if status.has_changed().unwrap_or(false) {
            let pd = status.borrow_and_update();
            last_voltage = Some((pd.t_ms, pd.vbus_mv));
        }
    }
    if !reply.pending.is_empty() {
        let tail = String::from_utf8_lossy(&reply.pending);
        hub.push_trigger_log(format!("< {tail}"));
        if cleared.is_ok() && ExitReply::accepted(tail.trim()) {
            return Ok(ExitEvidence::Confirmed);
        }
    }
    if last_voltage.is_some_and(|(t, mv)| reply.link_down(t, mv)) {
        return Ok(ExitEvidence::LinkDown);
    }
    Err(if cleared.is_err() {
        "退出回执无法核对"
    } else {
        "未收到 PD 退出确认"
    }
    .into())
}

fn parse_pdo(line: &str, index: u8) -> Option<TriggerPdoInfo> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("Fixed:") {
        let mut parts = rest.split_whitespace();
        let voltage = parse_voltage(parts.next()?)?;
        let current = parse_current(parts.next()?)?;
        return Some(TriggerPdoInfo {
            index,
            kind: TRIGGER_KIND_FIXED,
            min_mv: voltage,
            max_mv: voltage,
            max_ma: current,
        });
    }
    if let Some(rest) = line.strip_prefix("PPS:") {
        let mut parts = rest.split_whitespace();
        let range = parts.next()?;
        let current = parse_current(parts.next()?)?;
        let (min, max) = range.split_once('-')?;
        return Some(TriggerPdoInfo {
            index,
            kind: TRIGGER_KIND_PPS,
            min_mv: parse_voltage(min)?,
            max_mv: parse_voltage(max)?,
            max_ma: current,
        });
    }
    None
}

fn parse_voltage(value: &str) -> Option<u16> {
    let value = value.trim_end_matches('V').trim();
    value
        .parse::<f64>()
        .ok()
        .map(|value| (value * 1000.0).round().clamp(0.0, u16::MAX as f64) as u16)
}

fn parse_current(value: &str) -> Option<u16> {
    let value = value.trim_end_matches('A').trim();
    value
        .parse::<f64>()
        .ok()
        .map(|value| (value * 1000.0).round().clamp(0.0, u16::MAX as f64) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_requires_complete_acknowledgement() {
        let mut reply = ExitReply::default();
        let mut lines = Vec::new();
        for _ in 0..16 {
            assert!(!reply.consume(b"ready:4945mV,0mA\r\n", |s| lines.push(s.to_owned())));
        }
        assert_eq!(lines.len(), 16);
        assert!(!reply.consume(b"not ok\n", |_| {}));
        assert!(!reply.consume(b"o", |_| {}));
        assert!(reply.consume(b"k\r", |_| {}));
        assert!(reply.consume(b"\nPDM mode exit\r\n", |_| {}));
        assert!(!reply.consume(b"ok", |_| {}));
        assert!(ExitReply::accepted("OK"));
        assert!(!ExitReply::accepted("ok but failed"));
    }

    #[test]
    fn only_new_low_voltage_after_detach_confirms_link_down() {
        let mut reply = ExitReply::default();
        assert!(!reply.link_down(90, 0));
        reply.event(PD_KIND_DISCONNECT, 100);
        assert!(!reply.link_down(99, 5));
        assert!(!reply.link_down(100, 5));
        assert!(!reply.link_down(150, 4944));
        assert!(reply.link_down(200, 7));
        reply.event(PD_KIND_CONNECT, 210);
        assert!(!reply.link_down(240, 0));
    }

    #[tokio::test]
    #[ignore = "requires a KM003C with a CDC interface"]
    async fn match_meter_ports() {
        let meters = crate::meter_serials().await.unwrap();
        assert!(!meters.is_empty());
        let mut ports = std::collections::HashSet::new();
        for serial in meters {
            let cfg = Config {
                serial: Some(serial),
                ..Default::default()
            };
            let port = find_port(&cfg).expect("CDC serial identity");
            assert!(ports.insert(port));
        }
    }

    #[test]
    fn parses_fixed_and_pps() {
        let fixed = parse_pdo("Fixed:     5.00V 3.00A", 1).expect("fixed");
        assert_eq!(fixed.kind, TRIGGER_KIND_FIXED);
        assert_eq!(fixed.min_mv, 5000);
        assert_eq!(fixed.max_mv, 5000);
        assert_eq!(fixed.max_ma, 3000);
        let pps = parse_pdo("PPS: 5.00-20.00V 3.25A", 2).expect("pps");
        assert_eq!(pps.kind, TRIGGER_KIND_PPS);
        assert_eq!(pps.min_mv, 5000);
        assert_eq!(pps.max_mv, 20000);
        assert_eq!(pps.max_ma, 3250);
    }

    #[test]
    fn parses_commands() {
        assert!(matches!(
            parse_command(&[0, 1, 2, 0]),
            Ok(TriggerCommand::Enter {
                kind: 1,
                emarker: 2,
                sink: 0
            })
        ));
        assert!(matches!(parse_command(&[1]), Ok(TriggerCommand::ReadPdo)));
        assert!(matches!(
            parse_command(&[2, 5, 0x2C, 0x1A, 0x10, 0x0E]),
            Ok(TriggerCommand::Request {
                index: 5,
                voltage_mv: 6700,
                current_ma: 3600
            })
        ));
        assert!(matches!(parse_command(&[3]), Ok(TriggerCommand::Close)));
        assert!(matches!(
            parse_command(&[4, b'p', b'd', b' ', b'c', b'm', b'd', b'=', b'1', b'8']),
            Ok(TriggerCommand::Raw(_))
        ));
    }
}
