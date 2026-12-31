use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use km003c_lib::device::{PID, VID};
use km003c_lib::uom::si::electric_current::ampere;
use km003c_lib::uom::si::electric_potential::volt;
use km003c_lib::uom::si::thermodynamic_temperature::degree_celsius;
use tokio::io::{AsyncWriteExt, BufStream};
use tokio::net::TcpStream;
use tokio::time::timeout;

use powerz_link::config::{Command, Config, rate_hz};
use powerz_link::hid::HidMeter;
use powerz_link::protocol::{Frame, Info, Kind, SampleBatch, Status, Telemetry, read_frame};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub async fn run(cfg: &Config) -> Result<()> {
    match cfg.command {
        Command::Version => writeln!(
            std::io::stdout(),
            "PowerZ Link {}",
            env!("CARGO_PKG_VERSION")
        )?,
        Command::List => {
            let mut count = 0;
            for device in nusb::list_devices()
                .await?
                .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
            {
                let serial = device.serial_number().unwrap_or("未知");
                if cfg.serial.as_deref().is_some_and(|s| s != serial) {
                    continue;
                }
                writeln!(
                    std::io::stdout(),
                    "KM003C  SN {serial}  USB {}:{}",
                    device.bus_id(),
                    device.device_address()
                )?;
                count += 1;
            }
            if count == 0 {
                return Err("未找到 KM003C".into());
            }
        }
        Command::Read => {
            let mut device =
                timeout(Duration::from_secs(5), HidMeter::open(cfg.serial.clone())).await??;
            let adc = timeout(Duration::from_secs(3), device.adc()).await??;
            writeln!(
                std::io::stdout(),
                "{}  CC1 {:.3} V  CC2 {:.3} V  D+ {:.3} V  D− {:.3} V",
                reading(
                    adc.vbus.get::<volt>(),
                    adc.ibus.get::<ampere>(),
                    Some(adc.temperature.get::<degree_celsius>())
                ),
                adc.cc1.get::<volt>(),
                adc.cc2.get::<volt>(),
                adc.vdp.get::<volt>(),
                adc.vdm.get::<volt>()
            )?;
        }
        Command::Stat => timeout(Duration::from_secs(5), monitor(cfg))
            .await
            .map_err(|_| "服务端无响应")??,
        Command::Watch => tokio::select! {
            result = monitor(cfg) => result?,
            result = tokio::signal::ctrl_c() => result?,
        },
        Command::Run => return Err("缺少服务入口".into()),
    }
    Ok(())
}

fn reading(v: f64, a: f64, temp: Option<f64>) -> String {
    let suffix = temp
        .filter(|v| (-40.0..=150.0).contains(v))
        .map(|value| format!("  {value:.1} °C"))
        .unwrap_or_default();
    let power = if (v * a).abs() < 0.0005 { 0.0 } else { v * a };
    let v = if v.abs() < 0.00005 { 0.0 } else { v };
    let a = if a.abs() < 0.00005 { 0.0 } else { a };
    format!("{v:.4} V  {a:.4} A  {power:.3} W{suffix}")
}

async fn monitor(cfg: &Config) -> Result<()> {
    let host = match cfg.bind {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    let stream = timeout(Duration::from_secs(3), TcpStream::connect((host, cfg.port)))
        .await
        .map_err(|_| "服务端连接超时")?
        .map_err(|_| format!("无法连接 {host}:{}", cfg.port))?;
    let mut socket = BufStream::new(stream);
    let mut last_ping = Instant::now();
    let mut last_output = None;
    let mut temperature = None;
    let mut online = false;
    let mut seq = 0u16;
    loop {
        let frame = timeout(Duration::from_secs(15), read_frame(&mut socket))
            .await
            .map_err(|_| "服务端无响应")??
            .ok_or("连接已断开")?;
        match frame.kind {
            Kind::Info => {
                let info = Info::decode(&frame.payload)?;
                online = info.connected;
                temperature = None;
                let mode = match info.mode {
                    0 => format!("Vendor  {} SPS", rate_hz(info.rate)),
                    1 => "HID".to_string(),
                    _ => "未连接".to_string(),
                };
                writeln!(
                    std::io::stdout(),
                    "{}",
                    format!("{}  {mode}  {}", info.name, info.firmware).trim_end()
                )?;
            }
            Kind::Status => {
                writeln!(
                    std::io::stdout(),
                    "{}",
                    Status::decode(&frame.payload)?.text
                )?;
                if !online && cfg.command == Command::Stat {
                    return Ok(());
                }
            }
            Kind::Telemetry => {
                let value = Telemetry::decode(&frame.payload)?;
                temperature = value
                    .temp_valid
                    .then_some(f64::from(value.temp_c_x100) / 100.0);
            }
            Kind::Samples
                if online
                    && last_output
                        .is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(500)) =>
            {
                if let Some(sample) = SampleBatch::decode(&frame.payload)?.samples.last() {
                    writeln!(
                        std::io::stdout(),
                        "{}",
                        reading(
                            f64::from(sample.vbus_uv) / 1e6,
                            f64::from(sample.ibus_ua) / 1e6,
                            temperature
                        )
                    )?;
                    last_output = Some(Instant::now());
                    if cfg.command == Command::Stat {
                        return Ok(());
                    }
                }
            }
            _ => {}
        }
        if last_ping.elapsed() >= Duration::from_secs(5) {
            let ping = Frame::new(Kind::Ping, seq, vec![0; 8]).encode()?;
            socket.write_all(&ping).await?;
            socket.flush().await?;
            last_ping = Instant::now();
            seq = seq.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_reverse_power_and_optional_temperature() {
        assert_eq!(
            reading(0.005, -0.0001, Some(-256.0)),
            "0.0050 V  -0.0001 A  0.000 W"
        );
        assert_eq!(
            reading(5.0, -2.5, Some(31.0)),
            "5.0000 V  -2.5000 A  -12.500 W  31.0 °C"
        );
        assert_eq!(reading(9.0, -0.000001, None), "9.0000 V  0.0000 A  0.000 W");
    }
}
