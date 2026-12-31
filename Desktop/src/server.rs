use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, BufWriter, DuplexStream};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, interval, timeout};
use tracing::{debug, info, warn};

use crate::config::{Config, rate_from_code};
use crate::discovery;
use crate::meter;
use crate::protocol::{
    self, Frame, Info, Kind, PdEventBatch, PdStatus, SampleBatch, Status, Telemetry,
    TriggerPdoList, TriggerStateInfo,
};
use crate::trigger::{self, TriggerCommand};

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("TCP 端口 {1} 监听失败：{0}")]
    Listen(io::Error, u16),
}

pub struct Hub {
    pub info: watch::Sender<Info>,
    pub status: watch::Sender<Status>,
    pub batches: broadcast::Sender<Arc<SampleBatch>>,
    pub rate: watch::Sender<u8>,
    pub telemetry: watch::Sender<Telemetry>,
    pub pd_status: watch::Sender<PdStatus>,
    pub pd_events: broadcast::Sender<Arc<PdEventBatch>>,
    pub trigger_cmd: std::sync::mpsc::Sender<TriggerCommand>,
    pub trigger_state: watch::Sender<TriggerStateInfo>,
    pub trigger_pdos: watch::Sender<TriggerPdoList>,
    pub trigger_log: broadcast::Sender<String>,
}

impl Hub {
    pub fn set_info(&self, value: Info) {
        if *self.info.borrow() != value {
            self.info.send_replace(value);
        }
    }

    pub fn set_status(&self, value: Status) {
        if *self.status.borrow() != value {
            self.status.send_replace(value);
        }
    }

    pub fn publish(&self, batch: SampleBatch) {
        if batch.samples.is_empty() {
            return;
        }
        let _ = self.batches.send(Arc::new(batch));
    }

    pub fn request_rate(&self, code: u8) -> bool {
        if rate_from_code(code).is_none() {
            return false;
        }
        self.rate.send_replace(code);
        true
    }

    pub fn publish_telemetry(&self, value: Telemetry) {
        self.telemetry.send_replace(value);
    }

    pub fn publish_pd_status(&self, value: PdStatus) {
        self.pd_status.send_replace(value);
    }

    pub fn publish_pd_events(&self, value: PdEventBatch) {
        if value.records.is_empty() {
            return;
        }
        let _ = self.pd_events.send(Arc::new(value));
    }

    pub fn set_trigger_state(&self, value: TriggerStateInfo) {
        self.trigger_state.send_replace(value);
    }

    pub fn publish_trigger_pdos(&self, value: TriggerPdoList) {
        self.trigger_pdos.send_replace(value);
    }

    pub fn push_trigger_log(&self, text: String) {
        let _ = self.trigger_log.send(text);
    }
}

pub struct Device {
    pub hub: Arc<Hub>,
    stop: watch::Sender<bool>,
    meter: Option<JoinHandle<()>>,
    serial: Option<JoinHandle<()>>,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.stop.send_replace(true);
    }
}

impl Device {
    pub fn start(cfg: Arc<Config>) -> Self {
        let (stop, shutdown) = watch::channel(false);
        let initial_rate = cfg.rate_code();
        let (info_tx, _) = watch::channel(Info {
            name: cfg.name.clone(),
            firmware: String::new(),
            rate: initial_rate,
            mode: 2,
            connected: false,
        });
        let (status_tx, _) = watch::channel(Status::waiting("正在连接仪表"));
        let (batch_tx, _) = broadcast::channel::<Arc<SampleBatch>>(16);
        let (rate_tx, rate_rx) = watch::channel(initial_rate);
        let (telemetry_tx, _) = watch::channel(Telemetry {
            t_ms: 0,
            temp_c_x100: 0,
            temp_valid: false,
        });
        let (pd_status_tx, _) = watch::channel(PdStatus {
            t_ms: 0,
            vbus_mv: 0,
            ibus_ma: 0,
            cc1_mv: 0,
            cc2_mv: 0,
        });
        let (pd_events_tx, _) = broadcast::channel::<Arc<PdEventBatch>>(16);
        let (trigger_tx, trigger_rx) = std::sync::mpsc::channel();
        let (trigger_state_tx, _) = watch::channel(TriggerStateInfo {
            state: protocol::TRIGGER_STATE_IDLE,
            text: "PD 诱骗未启动".to_string(),
        });
        let (trigger_pdos_tx, _) = watch::channel(TriggerPdoList { pdos: Vec::new() });
        let (trigger_log_tx, _) = broadcast::channel::<String>(64);
        let hub = Arc::new(Hub {
            info: info_tx,
            status: status_tx,
            batches: batch_tx,
            rate: rate_tx,
            telemetry: telemetry_tx,
            pd_status: pd_status_tx,
            pd_events: pd_events_tx,
            trigger_cmd: trigger_tx,
            trigger_state: trigger_state_tx,
            trigger_pdos: trigger_pdos_tx,
            trigger_log: trigger_log_tx,
        });

        let serial = {
            let trigger_cfg = cfg.clone();
            let trigger_hub = hub.clone();
            let trigger_shutdown = shutdown.clone();
            tokio::task::spawn_blocking(move || {
                trigger::run(trigger_cfg, trigger_hub, trigger_rx, trigger_shutdown)
            })
        };
        let meter = tokio::spawn(meter::run(cfg, hub.clone(), shutdown, rate_rx));
        Self {
            hub,
            stop,
            meter: Some(meter),
            serial: Some(serial),
        }
    }

    pub fn connect(&self) -> DuplexStream {
        let (app, core) = tokio::io::duplex(256 * 1024);
        let (reader, writer) = tokio::io::split(core);
        tokio::spawn(session(
            reader,
            writer,
            "本机".to_owned(),
            self.hub.clone(),
            self.stop.subscribe(),
            true,
        ));
        app
    }

    pub async fn close(mut self) {
        self.stop.send_replace(true);
        for task in [self.meter.take(), self.serial.take()]
            .into_iter()
            .flatten()
        {
            if let Err(error) = task.await {
                warn!("仪表任务异常结束：{error}");
            }
        }
    }
}

pub async fn bind(cfg: &Config) -> Result<TcpListener, ServerError> {
    TcpListener::bind((cfg.bind, cfg.port))
        .await
        .map_err(|err| ServerError::Listen(err, cfg.port))
}

pub async fn run(cfg: Arc<Config>, shutdown: watch::Receiver<bool>) -> Result<(), ServerError> {
    let listener = bind(&cfg).await?;
    let device = Device::start(cfg.clone());
    let result = serve(listener, cfg, device.hub.clone(), shutdown).await;
    device.close().await;
    result
}

pub async fn serve(
    listener: TcpListener,
    cfg: Arc<Config>,
    hub: Arc<Hub>,
    shutdown: watch::Receiver<bool>,
) -> Result<(), ServerError> {
    let allow_control = cfg.allow_control;
    if cfg.discovery {
        let info_rx = hub.info.subscribe();
        tokio::spawn(discovery::run(cfg.clone(), info_rx, shutdown.clone()));
    }
    info!(
        "TCP 端口 {} 已就绪，{}",
        cfg.port,
        if allow_control {
            "允许远程控制"
        } else {
            "只读"
        }
    );
    if cfg.discovery {
        info!("UDP 发现端口 {} 已就绪", cfg.discovery_port);
    }

    let mut shutdown = shutdown;
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            result = listener.accept() => {
                match result {
                    Ok((stream, peer)) => {
                        info!("客户端 {peer} 已连接");
                        let hub = hub.clone();
                        let shutdown = shutdown.clone();
                        if let Err(err) = stream.set_nodelay(true) {
                            debug!("客户端 {peer} 关闭 Nagle 失败：{err}");
                        }
                        let (reader, writer) = stream.into_split();
                        tokio::spawn(session(reader, writer, peer.to_string(), hub, shutdown, allow_control));
                    }
                    Err(err) => warn!("接受客户端失败：{err}"),
                }
            }
        }
    }
    info!("服务已停止");
    Ok(())
}

async fn session(
    read_half: impl AsyncRead + Unpin,
    write_half: impl AsyncWrite + Unpin,
    peer: String,
    hub: Arc<Hub>,
    mut shutdown: watch::Receiver<bool>,
    allow_control: bool,
) {
    let reader = BufReader::new(read_half);
    let mut writer = BufWriter::new(write_half);
    let mut seq = 0u16;
    let mut info_rx = hub.info.subscribe();
    let mut status_rx = hub.status.subscribe();
    let mut batch_rx = hub.batches.subscribe();
    let mut telemetry_rx = hub.telemetry.subscribe();
    let mut pd_status_rx = hub.pd_status.subscribe();
    let mut pd_events_rx = hub.pd_events.subscribe();
    let mut trigger_state_rx = hub.trigger_state.subscribe();
    let mut trigger_pdos_rx = hub.trigger_pdos.subscribe();
    let mut trigger_log_rx = hub.trigger_log.subscribe();
    let mut last_seen = Instant::now();
    let mut ticker = interval(Duration::from_secs(10));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let initial_info = hub.info.borrow().encode();
    if send(&mut writer, &mut seq, Kind::Info, initial_info)
        .await
        .is_err()
    {
        return;
    }
    let initial_status = hub.status.borrow().encode();
    if send(&mut writer, &mut seq, Kind::Status, initial_status)
        .await
        .is_err()
    {
        return;
    }
    let initial_telemetry = hub.telemetry.borrow().encode();
    if send(&mut writer, &mut seq, Kind::Telemetry, initial_telemetry)
        .await
        .is_err()
    {
        return;
    }
    let initial_pd = hub.pd_status.borrow().encode();
    if send(&mut writer, &mut seq, Kind::PdStatus, initial_pd)
        .await
        .is_err()
    {
        return;
    }
    let initial_trigger_state = hub.trigger_state.borrow().encode();
    if send(
        &mut writer,
        &mut seq,
        Kind::TriggerState,
        initial_trigger_state,
    )
    .await
    .is_err()
    {
        return;
    }
    let initial_trigger_pdos = hub.trigger_pdos.borrow().encode();
    if send(
        &mut writer,
        &mut seq,
        Kind::TriggerPdo,
        initial_trigger_pdos,
    )
    .await
    .is_err()
    {
        return;
    }

    // Preserve partially read frames while telemetry is sent.
    let read_next = async |mut reader| {
        let frame = protocol::read_frame(&mut reader).await;
        (reader, frame)
    };
    let pending = read_next(reader);
    tokio::pin!(pending);
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = ticker.tick() => {
                if last_seen.elapsed() > Duration::from_secs(45) {
                    debug!("客户端 {peer} 长时间无消息，断开");
                    break;
                }
            }
            (reader, result) = &mut pending => {
                pending.set(read_next(reader));
                match result {
                    Ok(Some(frame)) => {
                        last_seen = Instant::now();
                        match frame.kind {
                            Kind::Ping => {
                                if send(&mut writer, &mut seq, Kind::Pong, frame.payload).await.is_err() {
                                    break;
                                }
                            }
                            Kind::TriggerCommand if !allow_control => {
                                let value = TriggerStateInfo { state: protocol::TRIGGER_STATE_ERROR, text: "服务端仅允许查看".to_owned() };
                                if send(&mut writer, &mut seq, Kind::TriggerState, value.encode()).await.is_err() { break; }
                            }
                            Kind::SetRate if allow_control => {
                                if let Some(code) = frame.payload.first().copied()
                                    && !hub.request_rate(code)
                                {
                                    debug!("客户端 {peer} 请求了无效采样率 {code}");
                                }
                            }
                            Kind::Hello => debug!("客户端 {peer} 打招呼"),
                            Kind::TriggerCommand => match trigger::parse_command(&frame.payload) {
                                Ok(command) => {
                                    if hub.trigger_cmd.send(command).is_err() {
                                        debug!("客户端 {peer} 的触令队列已满");
                                    }
                                }
                                Err(err) => debug!("客户端 {peer} 触发命令无效：{err}"),
                            },
                            _ => {}
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        debug!("客户端 {peer} 读取结束：{err}");
                        break;
                    }
                }
            }
            changed = info_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let payload = info_rx.borrow().encode();
                if send(&mut writer, &mut seq, Kind::Info, payload).await.is_err() {
                    break;
                }
            }
            changed = status_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let payload = status_rx.borrow().encode();
                if send(&mut writer, &mut seq, Kind::Status, payload).await.is_err() {
                    break;
                }
            }
            changed = telemetry_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let payload = telemetry_rx.borrow().encode();
                if send(&mut writer, &mut seq, Kind::Telemetry, payload).await.is_err() {
                    break;
                }
            }
            changed = pd_status_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let payload = pd_status_rx.borrow().encode();
                if send(&mut writer, &mut seq, Kind::PdStatus, payload).await.is_err() {
                    break;
                }
            }
            result = pd_events_rx.recv() => {
                match result {
                    Ok(events) => {
                        let payload = match events.encode() {
                            Ok(payload) => payload,
                            Err(err) => {
                                warn!("PD 帧编码失败：{err}");
                                continue;
                            }
                        };
                        if send(&mut writer, &mut seq, Kind::PdEvents, payload).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            changed = trigger_state_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let payload = trigger_state_rx.borrow().encode();
                if send(&mut writer, &mut seq, Kind::TriggerState, payload).await.is_err() {
                    break;
                }
            }
            changed = trigger_pdos_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let payload = trigger_pdos_rx.borrow().encode();
                if send(&mut writer, &mut seq, Kind::TriggerPdo, payload).await.is_err() {
                    break;
                }
            }
            result = trigger_log_rx.recv() => {
                match result {
                    Ok(line) => {
                        if send(&mut writer, &mut seq, Kind::TriggerLog, line.into_bytes()).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            result = batch_rx.recv() => {
                match result {
                    Ok(batch) => {
                        let payload = match batch.encode() {
                            Ok(payload) => payload,
                            Err(err) => {
                                warn!("采样帧编码失败：{err}");
                                continue;
                            }
                        };
                        if send(&mut writer, &mut seq, Kind::Samples, payload).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
    info!("客户端 {peer} 已断开");
}

async fn send<W>(
    writer: &mut W,
    seq: &mut u16,
    kind: Kind,
    payload: Vec<u8>,
) -> Result<(), protocol::ProtoError>
where
    W: AsyncWrite + Unpin,
{
    let frame = Frame::new(kind, *seq, payload);
    *seq = seq.wrapping_add(1);
    let bytes = frame.encode()?;
    let write = async {
        writer.write_all(&bytes).await?;
        writer.flush().await
    };
    timeout(Duration::from_secs(5), write).await.map_err(|_| {
        protocol::ProtoError::Io(io::Error::new(io::ErrorKind::TimedOut, "发送超时"))
    })??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MeterMode;
    use crate::protocol::{parse_ping, ping_payload};
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn local_control_and_read_only_tcp_are_independent() {
        let cfg = Arc::new(Config {
            bind: "127.0.0.1".parse().unwrap(),
            port: 0,
            discovery: false,
            allow_control: false,
            mode: MeterMode::Hid,
            serial: Some("powerz-link-unit-test".into()),
            ..Config::default()
        });
        let device = Device::start(cfg.clone());
        let listener = bind(&cfg).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, signal) = watch::channel(false);
        let task = tokio::spawn(serve(listener, cfg, device.hub.clone(), signal));
        let mut client = TcpStream::connect(addr).await.unwrap();
        let mut local = device.connect();
        async fn request(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), rate: u8) -> bool {
            let mut denied = false;
            for (kind, payload) in [(Kind::SetRate, vec![rate]), (Kind::Ping, ping_payload(1))] {
                stream
                    .write_all(&Frame::new(kind, 0, payload).encode().unwrap())
                    .await
                    .unwrap();
            }
            loop {
                let frame = timeout(Duration::from_secs(2), protocol::read_frame(stream))
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                if frame.kind == Kind::TriggerState {
                    denied |= TriggerStateInfo::decode(&frame.payload).unwrap().state
                        == protocol::TRIGGER_STATE_ERROR;
                }
                if frame.kind == Kind::Pong {
                    return denied;
                }
            }
        }
        let initial = *device.hub.rate.borrow();
        let next = (initial + 1) % 4;
        client
            .write_all(
                &Frame::new(Kind::TriggerCommand, 0, vec![1])
                    .encode()
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(request(&mut client, next).await);
        assert_eq!(*device.hub.rate.borrow(), initial);
        assert!(!request(&mut local, next).await);
        assert_eq!(*device.hub.rate.borrow(), next);
        stop.send_replace(true);
        timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        device.close().await;
    }

    #[tokio::test]
    async fn serves_info_and_pong() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("free port");
            listener.local_addr().expect("local addr").port()
        };
        let cfg = Config {
            bind: "127.0.0.1".parse().expect("bind"),
            port,
            discovery: false,
            mode: MeterMode::Hid,
            serial: Some("powerz-link-unit-test".to_owned()),
            ..Config::default()
        };
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let handle = tokio::spawn(run(Arc::new(cfg), shutdown_rx));
        let mut stream = None;
        for _ in 0..50 {
            match TcpStream::connect(("127.0.0.1", port)).await {
                Ok(value) => {
                    stream = Some(value);
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
        let mut stream = stream.expect("connect");
        let info = protocol::read_frame(&mut stream)
            .await
            .expect("read info")
            .expect("info frame");
        assert_eq!(info.kind, Kind::Info);
        let status = protocol::read_frame(&mut stream)
            .await
            .expect("read status")
            .expect("status frame");
        assert_eq!(status.kind, Kind::Status);
        let ping = Frame::new(Kind::Ping, 9, ping_payload(1234))
            .encode()
            .expect("ping encode");
        stream.write_all(&ping[..3]).await.expect("ping header");
        tokio::time::sleep(Duration::from_millis(50)).await;
        stream.write_all(&ping[3..]).await.expect("ping write");
        stream.flush().await.expect("ping flush");
        let mut saw_pong = false;
        for _ in 0..10 {
            let frame = timeout(Duration::from_secs(2), protocol::read_frame(&mut stream))
                .await
                .expect("pong timeout")
                .expect("read reply")
                .expect("reply frame");
            if frame.kind == Kind::Pong {
                assert_eq!(parse_ping(&frame.payload).expect("pong payload"), 1234);
                saw_pong = true;
                break;
            }
        }
        assert!(saw_pong);
        let _ = shutdown_tx.send(true);
        let _ = timeout(Duration::from_secs(3), handle).await;
    }
}
