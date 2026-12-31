use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use eframe::egui::Context;
use powerz_link::config::{Config, MeterMode, rate_from_code};
use powerz_link::protocol::*;
use powerz_link::{discovery, server};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UdpSocket};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{interval, timeout};

use crate::gui::history::{CsvSource, History, read_log};
use crate::gui::record::{StopRule, StopTimer};
use crate::gui::shares::Shares;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Usb,
    Shared,
    Remote,
}

#[derive(Clone)]
pub struct Target {
    pub source: Source,
    pub host: String,
    pub port: u16,
    pub rate: u8,
    pub mode: MeterMode,
    pub serial: String,
    pub phone_control: bool,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            source: Source::Usb,
            host: "127.0.0.1".into(),
            port: 47820,
            rate: 2,
            mode: MeterMode::Auto,
            serial: String::new(),
            phone_control: false,
        }
    }
}

pub enum Command {
    Rate(u8),
    Trigger(Vec<u8>),
    Record(Option<(PathBuf, StopRule)>),
}

#[derive(Default, Clone)]
pub struct Panel {
    pub shared_port: Option<u16>,
    pub status: String,
    pub connected: bool,
    pub info: Option<Info>,
    pub telemetry: Option<Telemetry>,
    pub pd: Option<PdStatus>,
    pub cable: crate::gui::cable::CableFeed,
    pub trigger: Option<TriggerStateInfo>,
    pub pdos: Vec<TriggerPdoInfo>,
    pub log: Arc<VecDeque<String>>,
    pub record: Option<PathBuf>,
    pub timer: StopTimer,
    pub auto_saved: bool,
    pub saved: Option<PathBuf>,
    pub error: String,
    pub generation: u64,
    pub events: usize,
}

impl Panel {
    pub fn online(&self) -> bool {
        self.connected && self.info.as_ref().is_some_and(|i| i.connected)
    }

    pub fn active(&self) -> bool {
        self.online()
            && self
                .trigger
                .as_ref()
                .is_some_and(|s| matches!(s.state, TRIGGER_STATE_READY | TRIGGER_STATE_REQUESTED))
    }
}

#[derive(Default)]
pub struct Live {
    pub panel: Panel,
    pub history: History,
    pub events: VecDeque<Arc<PdRecord>>,
}

impl Live {
    fn clear_device(&mut self) {
        self.history.interrupt();
        self.panel.timer.interrupt();
        self.panel.pd = None;
        self.panel.cable = Default::default();
        self.panel.telemetry = None;
        self.panel.pdos.clear();
        self.panel.trigger = None;
        self.panel.generation += 1;
    }

    pub fn ingest(&mut self, frame: &Frame) -> Result<Option<usize>, ProtoError> {
        let mut cutoff = None;
        let bytes = &frame.payload;
        match frame.kind {
            Kind::Info => {
                let info = Info::decode(bytes)?;
                if !info.connected {
                    self.clear_device();
                }
                self.panel.info = Some(info);
            }
            Kind::Status => self.panel.status = Status::decode(bytes)?.text,
            Kind::Telemetry => self.panel.telemetry = Some(Telemetry::decode(bytes)?),
            Kind::PdStatus => self.panel.pd = Some(PdStatus::decode(bytes)?),
            Kind::Samples => {
                for (i, sample) in SampleBatch::decode(bytes)?.samples.into_iter().enumerate() {
                    self.history.push(sample);
                    if cutoff.is_none()
                        && self.panel.record.is_some()
                        && self.panel.timer.observe(sample)
                    {
                        cutoff = Some(i + 1);
                    }
                }
            }
            Kind::PdEvents => {
                for row in PdEventBatch::decode(bytes)?.records {
                    self.panel.cable.observe(&row);
                    if self.events.len() == 3000 {
                        self.events.pop_front();
                    }
                    self.events.push_back(Arc::new(row));
                }
                self.panel.events = self.events.len();
            }
            Kind::TriggerPdo => self.panel.pdos = TriggerPdoList::decode(bytes)?.pdos,
            Kind::TriggerState => self.panel.trigger = Some(TriggerStateInfo::decode(bytes)?),
            Kind::TriggerLog => {
                let log = Arc::make_mut(&mut self.panel.log);
                if log.len() == 200 {
                    log.pop_front();
                }
                log.push_back(String::from_utf8_lossy(bytes).into_owned());
            }
            _ => {}
        }
        Ok(cutoff)
    }
}

pub type Shared = Arc<Mutex<Live>>;

pub fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[derive(Default)]
pub struct Scan {
    pub hosts: Vec<(String, String, u16, bool)>,
}

struct Running {
    commands: mpsc::Sender<Command>,
    cancel: watch::Sender<bool>,
    task: JoinHandle<()>,
}

pub struct Backend {
    rt: Handle,
    shares: Shares,
    current: Option<Running>,
    foreground: Arc<AtomicBool>,
    pub live: Shared,
    pub opened: Option<(PathBuf, Shared)>,
    pub notice: Arc<Mutex<String>>,
    loading: Option<(PathBuf, std::sync::mpsc::Receiver<Result<Live, String>>)>,
    ctx: Context,
}

impl Backend {
    pub fn new(ctx: Context, rt: Handle, shares: Shares) -> Self {
        Self {
            rt,
            shares,
            current: None,
            foreground: Arc::default(),
            live: Shared::default(),
            opened: None,
            notice: Default::default(),
            loading: None,
            ctx,
        }
    }

    pub fn set_foreground(&self, visible: bool) {
        self.foreground.store(visible, Ordering::Relaxed);
    }

    pub fn running(&self) -> bool {
        self.current.as_ref().is_some_and(|c| !c.task.is_finished())
    }

    pub fn start(&mut self, target: Target) {
        if self.running() {
            return;
        }
        let rt = &self.rt;
        self.opened = None;
        self.loading = None;
        lock(&self.notice).clear();
        let live = Shared::default();
        {
            let mut model = lock(&live);
            model.panel.status = "正在连接".into();
            let mut last = lock(&self.live);
            model.panel.saved = last.panel.saved.take();
            model.panel.auto_saved = last.panel.auto_saved;
        }
        let foreground = self.foreground.clone();
        let shares = self.shares.clone();
        self.live = live.clone();
        let (commands, mut rx) = mpsc::channel(32);
        let (cancel, stop) = watch::channel(false);
        let ctx = self.ctx.clone();
        let task = rt.spawn(async move {
            let mut worker = Worker {
                live,
                ctx,
                foreground,
                shares,
                recording: None,
                seq: 0,
            };
            let result = worker.run(target, &mut rx, stop).await;
            worker.finish_record(false);
            {
                let mut state = lock(&worker.live);
                state.panel.connected = false;
                state.panel.shared_port = None;
                state.clear_device();
                state.panel.status = match result {
                    Ok(()) => "已断开".into(),
                    Err(e) => e.to_string(),
                };
            }
            worker.ctx.request_repaint();
        });
        self.current = Some(Running {
            commands,
            cancel,
            task,
        });
    }

    pub fn stop(&self) {
        if let Some(session) = &self.current
            && !session.task.is_finished()
        {
            lock(&self.live).panel.status = "正在断开".into();
            session.cancel.send_replace(true);
        }
    }

    pub fn send(&self, command: Command) {
        if self.opened.is_some()
            || !self
                .current
                .as_ref()
                .is_some_and(|s| !*s.cancel.borrow() && s.commands.try_send(command).is_ok())
        {
            *lock(&self.notice) = "当前无法发送，请检查连接".into();
        }
    }

    pub fn stopping(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|s| *s.cancel.borrow() && !s.task.is_finished())
    }

    pub fn open(&mut self, path: PathBuf) {
        let rt = &self.rt;
        if self.loading.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.loading = Some((path.clone(), rx));
        let ctx = self.ctx.clone();
        *lock(&self.notice) = "正在读取记录…".into();
        rt.spawn_blocking(move || {
            let mut live = Live::default();
            let result = read_log(&path, |frame| {
                live.ingest(&frame).map(|_| ()).map_err(io::Error::other)
            })
            .map(|_| live)
            .map_err(|e| format!("读取失败：{e}"));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) {
        if let Some((path, rx)) = &self.loading {
            match rx.try_recv() {
                Ok(Ok(live)) => {
                    self.opened = Some((path.clone(), Arc::new(Mutex::new(live))));
                    lock(&self.notice).clear();
                }
                Ok(Err(e)) => *lock(&self.notice) = e,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    *lock(&self.notice) = "读取中断".into()
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
            }
            self.loading = None;
        }
    }

    pub fn export(&self, input: PathBuf, output: PathBuf, reverse: bool) {
        self.export_source(CsvSource::Recording(input, None), output, reverse);
    }

    pub fn export_window(&self, window: (f64, f64), reverse: bool) {
        let source = if let Some((path, _)) = &self.opened {
            CsvSource::Recording(path.clone(), Some(window))
        } else {
            let model = lock(&self.live);
            match model.history.raw_window(window.0, window.1) {
                Ok(data) => CsvSource::Samples {
                    start: model.history.start,
                    data,
                },
                Err(e) => {
                    drop(model);
                    *lock(&self.notice) = e.to_string();
                    return;
                }
            }
        };
        let name = format!("PowerZ_{:.3}-{:.3}s.csv", window.0, window.1);
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name(name)
            .save_file()
        {
            self.export_source(source, path, reverse);
        }
    }

    fn export_source(&self, source: CsvSource, output: PathBuf, reverse: bool) {
        let rt = &self.rt;
        let notice = self.notice.clone();
        let ctx = self.ctx.clone();
        *lock(&notice) = "正在导出…".into();
        rt.spawn_blocking(move || {
            *lock(&notice) = match source.write(&output, reverse) {
                Ok(()) => format!("已导出 {}", output.display()),
                Err(e) => format!("导出失败：{e}"),
            };
            ctx.request_repaint();
        });
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        if let Some(session) = self.current.take() {
            session.cancel.send_replace(true);
            let _ = self
                .rt
                .block_on(async { timeout(Duration::from_secs(3), session.task).await });
        }
    }
}

pub async fn discover() -> io::Result<Scan> {
    let mut found = Scan::default();
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_broadcast(true)?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    for ip in [Ipv4Addr::LOCALHOST, Ipv4Addr::BROADCAST] {
        let _ = socket
            .send_to(&discovery::request(nonce), (ip, 47821))
            .await;
    }
    let mut bytes = [0; 256];
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1600);
    while let Ok(Ok((n, addr))) =
        tokio::time::timeout_at(deadline, socket.recv_from(&mut bytes)).await
    {
        if let Some(reply) = discovery::parse_response(&bytes[..n])
            && reply.nonce == nonce
            && reply.tcp_port != 0
        {
            let host = if addr.ip().is_loopback()
                || std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
                    .and_then(|s| {
                        s.connect(addr)?;
                        s.local_addr()
                    })
                    .is_ok_and(|local| local.ip() == addr.ip())
            {
                Ipv4Addr::LOCALHOST.to_string()
            } else {
                addr.ip().to_string()
            };
            if !found
                .hosts
                .iter()
                .any(|(_, ip, p, _)| ip == &host && *p == reply.tcp_port)
            {
                found
                    .hosts
                    .push((reply.name, host, reply.tcp_port, reply.connected));
            }
        }
    }
    Ok(found)
}

struct Worker {
    shares: Shares,
    live: Shared,
    ctx: Context,
    foreground: Arc<AtomicBool>,
    recording: Option<BufWriter<File>>,
    seq: u16,
}

impl Worker {
    fn status(&self, text: impl Into<String>) {
        lock(&self.live).panel.status = text.into();
        self.ctx.request_repaint();
    }

    fn finish_record(&mut self, auto: bool) {
        if let Some(mut writer) = self.recording.take() {
            let mut state = lock(&self.live);
            state.panel.timer = StopTimer::default();
            if let Err(e) = writer.flush() {
                state.panel.error = format!("写入失败：{e}");
                state.panel.record = None;
            } else {
                state.panel.saved = state.panel.record.take();
                state.panel.auto_saved = auto && state.panel.saved.is_some();
            }
        }
    }

    fn fail_record(&mut self, error: io::Error) {
        self.recording = None;
        let mut state = lock(&self.live);
        state.panel.record = None;
        state.panel.timer = StopTimer::default();
        state.panel.error = format!("记录写入失败：{error}");
        self.ctx.request_repaint();
    }

    fn record(&mut self, request: Option<(PathBuf, StopRule)>) -> io::Result<()> {
        self.finish_record(false);
        if let Some((path, rule)) = request {
            let file = File::create_new(&path)?;
            let mut writer = BufWriter::with_capacity(65536, file);
            let info = lock(&self.live).panel.info.clone();
            if let Some(info) = info {
                writer.write_all(
                    &Frame::new(Kind::Info, 0, info.encode())
                        .encode()
                        .map_err(io::Error::other)?,
                )?;
            }
            self.recording = Some(writer);
            let mut state = lock(&self.live);
            state.panel.record = Some(path);
            state.panel.auto_saved = false;
            state.panel.timer = StopTimer::new(rule);
        }
        Ok(())
    }

    async fn run(
        &mut self,
        target: Target,
        rx: &mut mpsc::Receiver<Command>,
        mut stop: watch::Receiver<bool>,
    ) -> io::Result<()> {
        if target.source != Source::Remote {
            let meters = powerz_link::meter_serials().await?;
            if (target.serial.is_empty() && meters.len() > 1)
                || meters.iter().filter(|s| **s == target.serial).count() > 1
            {
                return Err(io::Error::other("无法区分同序列号仪表，请检查 USB 连接"));
            }
            let mut cfg = Config::default();
            cfg.port = target.port;
            cfg.discovery = false;
            cfg.allow_control = target.phone_control;
            cfg.name = format!("KM003C · {}", target.port);
            cfg.mode = target.mode;
            cfg.serial = Some(target.serial).filter(|s| !s.trim().is_empty());
            cfg.rate = rate_from_code(target.rate).unwrap_or(cfg.rate);
            let cfg = Arc::new(cfg);
            let listener = if target.source == Source::Shared {
                Some(server::bind(&cfg).await.map_err(io::Error::other)?)
            } else {
                None
            };
            let device = server::Device::start(cfg.clone());
            let serving = if let Some(listener) = listener {
                if let Err(e) = self
                    .shares
                    .add(target.port, device.hub.info.subscribe())
                    .await
                {
                    lock(&self.live).panel.error =
                        format!("自动发现不可用，请手动连接 TCP {}：{e}", target.port);
                }
                lock(&self.live).panel.shared_port = Some(target.port);
                let (cancel, shutdown) = watch::channel(false);
                let task = tokio::spawn(server::serve(
                    listener,
                    cfg.clone(),
                    device.hub.clone(),
                    shutdown,
                ));
                Some((cancel, task))
            } else {
                None
            };
            let result = self.session(device.connect(), rx, &mut stop).await;
            if let Some((cancel, task)) = serving {
                cancel.send_replace(true);
                self.shares.remove(target.port).await;
                if let Err(e) = task.await {
                    lock(&self.live).panel.error = format!("共享结束异常：{e}");
                }
            }
            device.close().await;
            return result;
        }
        let host = target
            .host
            .trim()
            .parse::<IpAddr>()
            .map_err(|_| io::Error::other("IP 地址无效"))?;
        let peer = (host, target.port);
        let mut wait = 1;
        while !*stop.borrow() {
            self.status("正在连接服务端");
            let socket = tokio::select! {
                _ = stop.changed() => return Ok(()),
                result = timeout(Duration::from_secs(4),TcpStream::connect(peer)) => result,
            };
            if let Ok(Ok(stream)) = socket {
                stream.set_nodelay(true)?;
                wait = 1;
                self.status("等待读数");
                while rx.try_recv().is_ok() {}
                let result = self.session(stream, rx, &mut stop).await;
                self.finish_record(false);
                let mut state = lock(&self.live);
                state.panel.connected = false;
                state.clear_device();
                if result.is_ok() || *stop.borrow() {
                    return Ok(());
                }
            }
            self.status(format!("连接中断，{wait} 秒后重试"));
            tokio::select! {
                _ = stop.changed() => return Ok(()),
                _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
            }
            wait = (wait * 2).min(10);
        }
        Ok(())
    }

    async fn session<S: AsyncRead + AsyncWrite + Unpin>(
        &mut self,
        stream: S,
        rx: &mut mpsc::Receiver<Command>,
        stop: &mut watch::Receiver<bool>,
    ) -> io::Result<()> {
        let (reader, mut writer) = tokio::io::split(stream);
        let next = async |mut reader| {
            let packet = read_frame(&mut reader).await;
            (reader, packet)
        };
        let pending = next(BufReader::new(reader));
        tokio::pin!(pending);
        let mut heartbeat = interval(Duration::from_secs(5));
        heartbeat.tick().await;
        let mut heard = Instant::now();
        let mut first = true;
        let mut last_redraw = Instant::now();
        while !*stop.borrow() {
            let outbound = tokio::select! {
                _ = stop.changed() => return Ok(()),
                _ = heartbeat.tick() => {
                    if heard.elapsed() > Duration::from_secs(15) {return Err(io::Error::other("服务端无响应"));}
                    if let Some(writer) = &mut self.recording && let Err(e) = writer.flush() {
                        self.fail_record(e);
                    }
                    Some((Kind::Ping, ping_payload(0)))
                }
                command = rx.recv() => {
                    match command {
                        None => return Ok(()),
                        Some(Command::Rate(rate)) => Some((Kind::SetRate,vec![rate])),
                        Some(Command::Trigger(bytes)) => Some((Kind::TriggerCommand,bytes)),
                        Some(Command::Record(path)) => {
                            if let Err(e) = self.record(path) {lock(&self.live).panel.error = format!("记录失败：{e}");}
                            self.ctx.request_repaint();
                            None
                        }
                    }
                }
                (reader, packet) = &mut pending => {
                    pending.set(next(reader));
                    let mut packet = packet.map_err(io::Error::other)?.ok_or_else(|| io::Error::other("连接关闭"))?;
                    if first && packet.kind != Kind::Info {return Err(io::Error::other("服务端协议不匹配"));}
                    heard = Instant::now();
                    let cutoff={
                        let mut state = lock(&self.live);
                        if first {
                            state.history = History::default();
                            state.events.clear();
                            state.panel.events = 0;
                            state.panel.connected = true;
                            state.panel.generation += 1;
                        }
                        state.ingest(&packet).map_err(io::Error::other)?
                    };
                    if let Some(count)=cutoff {
                        let mut batch=SampleBatch::decode(&packet.payload).map_err(io::Error::other)?;
                        batch.samples.truncate(count);
                        packet.payload=batch.encode().map_err(io::Error::other)?;
                    }
                    if let Some(file) = &mut self.recording && packet.kind != Kind::Pong {
                        let bytes = packet.encode().map_err(io::Error::other)?;
                        if let Err(e) = file.write_all(&bytes) {
                            self.fail_record(e);
                        }
                    }
                    if cutoff.is_some() && self.recording.is_some(){
                        self.finish_record(true);
                        self.ctx.request_repaint();
                    }
                    let gap = if self.foreground.load(Ordering::Relaxed) { 33 } else { 250 };
                    if !matches!(packet.kind, Kind::Samples | Kind::PdEvents | Kind::Telemetry | Kind::PdStatus) || last_redraw.elapsed() >= Duration::from_millis(gap) {
                        last_redraw = Instant::now();
                        self.ctx.request_repaint();
                    }
                    if first {
                        first = false;
                        Some((Kind::Hello, b"PowerZ Link Desktop".to_vec()))
                    } else {None}
                }
            };
            if let Some((kind, payload)) = outbound {
                let bytes = Frame::new(kind, self.seq, payload)
                    .encode()
                    .map_err(io::Error::other)?;
                self.seq = self.seq.wrapping_add(1);
                timeout(Duration::from_secs(3), writer.write_all(&bytes))
                    .await
                    .map_err(|_| io::Error::other("发送超时"))??;
            }
        }
        Ok(())
    }
}
