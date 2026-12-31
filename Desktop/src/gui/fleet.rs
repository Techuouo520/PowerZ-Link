use std::net::IpAddr;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use eframe::egui::Context;
use powerz_link::config::MeterMode;
use tokio::runtime::{Builder, Runtime};

use crate::gui::backend::{self, Backend, Source, Target, lock};
use crate::gui::chart::Chart;
use crate::gui::pd::{Controls, Inspector};

impl Target {
    pub fn key(&self) -> String {
        if self.source == Source::Remote {
            if self.host.contains(':') {
                format!("[{}]:{}", self.host, self.port)
            } else {
                format!("{}:{}", self.host, self.port)
            }
        } else {
            format!("usb:{}", self.serial)
        }
    }

    pub fn id_label(&self) -> String {
        if self.source == Source::Remote {
            self.key()
        } else if self.serial.is_empty() {
            "USB · 无序列号".into()
        } else {
            format!("SN  {}", self.serial)
        }
    }

    pub fn network(host: &str, port: u16) -> Option<Self> {
        let ip = host.trim().parse::<IpAddr>().ok()?;
        if ip.is_unspecified() || ip.is_multicast() || port == 0 {
            return None;
        }
        Some(Self {
            source: Source::Remote,
            host: ip.to_string(),
            port,
            ..Default::default()
        })
    }

    pub fn usb(serial: &str) -> Self {
        Self {
            serial: serial.to_owned(),
            ..Default::default()
        }
    }
}

pub struct Station {
    pub target: Target,
    pub name: String,
    pub alias: String,
    pub present: bool,
    pub saved: bool,
    pub backend: Backend,
    pub chart: Chart,
    pub pd: Controls,
    pub messages: Inspector,
    pub restarting: bool,
    pub reverse: bool,
    generation: u64,
}

impl Station {
    pub fn title(&self) -> &str {
        if !self.alias.trim().is_empty() {
            self.alias.trim()
        } else {
            &self.name
        }
    }

    pub fn connect(&mut self) {
        self.restarting = false;
        self.saved = true;
        self.chart = Chart::default();
        self.messages = Inspector::default();
        self.pd = Controls::default();
        self.backend.start(self.target.clone());
    }

    pub fn restart(&mut self) {
        if self.backend.running() {
            self.restarting = true;
            self.backend.stop();
        } else {
            self.connect();
        }
    }

    pub fn stop(&mut self) {
        self.restarting = false;
        self.backend.stop();
    }

    pub fn poll(&mut self, ctx: &Context, visible: bool) {
        if self.backend.stopping() || self.restarting {
            ctx.request_repaint_after(Duration::from_millis(75));
        }
        if self.restarting && !self.backend.running() {
            self.connect();
        }
        let live = self.backend.live.clone();
        let model = lock(&live);
        let panel = &model.panel;
        if self.target.source == Source::Remote
            && let Some(info) = &panel.info
            && !info.name.is_empty()
        {
            self.name = info.name.clone();
        }
        if panel.generation != self.generation && panel.online() {
            self.generation = panel.generation;
            self.chart = Chart::default();
            self.messages = Inspector::default();
        }
        let snapshot = panel.clone();
        drop(model);
        self.pd.sync(ctx, &self.backend, &snapshot, visible);
    }

    pub fn persist(&self) -> String {
        let t = &self.target;
        let id = if t.source == Source::Remote {
            &t.host
        } else {
            &t.serial
        };
        let source = if t.source == Source::Remote {
            "lan"
        } else {
            "usb"
        };
        let alias = self.alias.replace(['\t', '\r', '\n'], " ");
        format!(
            "{source}\t{id}\t{}\t{}\t{:?}\t{}\t{alias}",
            t.port, t.rate, t.mode, self.reverse
        )
    }
}

enum Found {
    Usb(Result<Vec<String>, String>),
    Network(Result<backend::Scan, String>),
}

pub struct Fleet {
    pub devices: Vec<Station>,
    pub current: Option<usize>,
    pub searching: bool,
    pub error: String,
    pub scanned: bool,
    pub last: String,
    pub auto: bool,
    init: bool,
    manual: bool,
    usb_scanned: bool,
    ctx: Context,
    tx: Sender<Found>,
    rx: Receiver<Found>,
    shares: crate::gui::shares::Shares,
    rt: Runtime,
}

impl Fleet {
    pub fn new(ctx: Context) -> std::io::Result<Self> {
        let fleet = Self::idle(ctx)?;
        fleet.watch_usb();
        Ok(fleet)
    }

    pub(crate) fn idle(ctx: Context) -> std::io::Result<Self> {
        let rt = Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .thread_name("powerz-io")
            .build()?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            devices: Vec::new(),
            current: None,
            searching: false,
            error: String::new(),
            scanned: false,
            last: String::new(),
            auto: true,
            init: true,
            manual: false,
            usb_scanned: false,
            ctx,
            tx,
            rx,
            shares: Default::default(),
            rt,
        })
    }

    fn watch_usb(&self) {
        let out = self.tx.clone();
        let repaint = self.ctx.clone();
        self.rt.spawn(async move {
            let mut previous = None;
            loop {
                let result = powerz_link::meter_serials()
                    .await
                    .map_err(|e| e.to_string());
                if previous.as_ref() != Some(&result) {
                    previous = Some(result.clone());
                    if out.send(Found::Usb(result)).is_err() {
                        break;
                    }
                    repaint.request_repaint();
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
    }

    pub fn reader(&self) -> Backend {
        Backend::new(
            self.ctx.clone(),
            self.rt.handle().clone(),
            self.shares.clone(),
        )
    }

    pub fn suppress_auto(&mut self) {
        self.manual = true;
    }

    pub fn add(&mut self, mut target: Target, name: String) -> usize {
        if let Some(index) = self
            .devices
            .iter()
            .position(|s| s.target.key() == target.key())
        {
            if !name.is_empty() {
                self.devices[index].name = name;
            }
            return index;
        }
        if target.source != Source::Remote {
            while self.devices.iter().any(|s| {
                s.target.port == target.port
                    && (s.target.source != Source::Remote || s.target.host == "127.0.0.1")
            }) {
                let Some(next) = target.port.checked_add(1) else {
                    break;
                };
                target.port = next;
            }
        }
        let index = self.devices.len();
        self.devices.push(Station {
            name: if name.is_empty() {
                if target.source == Source::Remote {
                    "局域网仪表".into()
                } else {
                    "KM003C".into()
                }
            } else {
                name
            },
            target,
            alias: String::new(),
            present: false,
            saved: false,
            backend: self.reader(),
            chart: Chart::default(),
            pd: Controls::default(),
            messages: Inspector::default(),
            restarting: false,
            reverse: false,
            generation: 0,
        });
        index
    }

    pub fn restore(&mut self, line: &str) {
        let mut fields = line.splitn(7, '\t');
        let (Some(kind), Some(id), Some(port), Some(rate), Some(mode), Some(reverse), Some(alias)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return;
        };
        let Ok(port) = port.parse::<u16>() else {
            return;
        };
        if port == 0 {
            return;
        }
        let mut target = match kind {
            "usb" => Target::usb(id),
            "lan" => {
                let Some(t) = Target::network(id, port) else {
                    return;
                };
                t
            }
            _ => return,
        };
        target.rate = rate.parse().ok().filter(|rate| *rate <= 3).unwrap_or(2);
        target.mode = match mode {
            "Hid" => MeterMode::Hid,
            "Vendor" => MeterMode::Vendor,
            _ => MeterMode::Auto,
        };
        target.port = port;
        let index = self.add(target, String::new());
        let device = &mut self.devices[index];
        device.saved = true;
        device.reverse = reverse == "true";
        device.alias = alias.to_string();
    }

    pub fn refresh(&mut self) {
        if self.searching {
            return;
        }
        self.searching = true;
        self.error.clear();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn(async move {
            let usb = powerz_link::meter_serials()
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(Found::Usb(usb));
            ctx.request_repaint();
            let lan = backend::discover().await.map_err(|e| e.to_string());
            let _ = tx.send(Found::Network(lan));
            ctx.request_repaint();
        });
    }

    fn found_usb(&mut self, serials: Vec<String>) {
        for device in &mut self.devices {
            if device.target.source != Source::Remote {
                device.present = false;
            }
        }
        for id in &serials {
            if (id.is_empty() && serials.len() > 1)
                || serials.iter().filter(|s| *s == id).count() > 1
            {
                self.error = "存在无法区分的 USB 仪表，请检查序列号".into();
                continue;
            }
            let index = self.add(Target::usb(id), String::new());
            self.devices[index].present = true;
        }
    }

    pub fn poll(&mut self) {
        while let Ok(found) = self.rx.try_recv() {
            match found {
                Found::Usb(result) => {
                    self.usb_scanned = true;
                    match result {
                        Ok(serials) => self.found_usb(serials),
                        Err(e) => self.error = format!("USB 扫描失败：{e}"),
                    }
                }
                Found::Network(result) => {
                    self.searching = false;
                    self.scanned = true;
                    match result {
                        Ok(scan) => {
                            for device in &mut self.devices {
                                if device.target.source == Source::Remote {
                                    device.present = false;
                                }
                            }
                            for (name, host, port, _) in scan.hosts {
                                if let Some(t) = Target::network(&host, port) {
                                    if self.devices.iter().any(|s| {
                                        host == "127.0.0.1"
                                            && lock(&s.backend.live).panel.shared_port == Some(port)
                                    }) {
                                        continue;
                                    }
                                    let i = self.add(t, name);
                                    self.devices[i].present = true;
                                }
                            }
                        }
                        Err(e) => self.error = format!("搜索失败：{e}"),
                    }
                }
            }
        }
        if self.init && self.usb_scanned && self.scanned {
            self.init = false;
            if self.manual {
                return;
            }
            let last = self
                .devices
                .iter()
                .position(|s| s.target.key() == self.last);
            let local = self.devices.iter().position(|s| {
                s.present && s.target.source == Source::Remote && s.target.host == "127.0.0.1"
            });
            let mut present = self
                .devices
                .iter()
                .enumerate()
                .filter(|(_, s)| s.present && s.target.source != Source::Remote);
            let usb = present
                .next()
                .map(|(i, _)| i)
                .filter(|_| present.next().is_none());
            self.current = last.or(local).or(usb);
            if let Some(i) = self.current
                && self.auto
                && (self.devices[i].present || self.devices[i].target.source == Source::Remote)
            {
                self.devices[i].connect();
            }
        }
    }

    pub fn next_online(&self) -> Option<usize> {
        let order = [true, false].into_iter().flat_map(|usb| {
            self.devices
                .iter()
                .enumerate()
                .filter(move |(_, s)| {
                    (s.target.source != Source::Remote) == usb && s.backend.running()
                })
                .map(|(i, _)| i)
        });
        let first = order.clone().next()?;
        order
            .skip_while(|&i| self.current != Some(i))
            .nth(1)
            .or(Some(first))
    }

    pub fn focus(&mut self, index: usize, connect: bool) {
        self.manual = true;
        self.current = Some(index);
        let s = &mut self.devices[index];
        if connect && (!s.backend.running() || s.backend.stopping()) {
            s.restart();
        }
        self.last = s.target.key();
    }

    pub fn remove(&mut self, index: usize) {
        if self.devices[index].backend.running() {
            return;
        }
        let key = self.devices.remove(index).target.key();
        if self.last == key {
            self.last.clear();
        }
        self.current = self.current.and_then(|i| {
            if i == index {
                None
            } else {
                Some(if i > index { i - 1 } else { i })
            }
        });
    }
}

impl Drop for Fleet {
    fn drop(&mut self) {
        for device in &mut self.devices {
            device.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::backend::Command;
    use crate::gui::history::export_csv;
    use powerz_link::protocol::{Frame, HEADER_LEN, Info, Kind, Sample, SampleBatch};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Instant;

    fn wait_for(mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "timeout waiting for connection state"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn receive(stream: &mut TcpStream) -> Frame {
        let mut header = [0u8; HEADER_LEN];
        stream.read_exact(&mut header).unwrap();
        let mut packet = header.to_vec();
        packet.resize(
            HEADER_LEN + u16::from_le_bytes([header[6], header[7]]) as usize,
            0,
        );
        stream.read_exact(&mut packet[HEADER_LEN..]).unwrap();
        Frame::decode(&packet).unwrap()
    }

    fn accept(listener: &TcpListener) -> TcpStream {
        listener.set_nonblocking(true).unwrap();
        let mut peer = None;
        wait_for(|| {
            peer = listener.accept().ok();
            peer.is_some()
        });
        let (mut peer, _) = peer.unwrap();
        peer.set_nonblocking(false).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let info = Info {
            name: "KM003C".into(),
            firmware: "test".into(),
            rate: 2,
            mode: 0,
            connected: true,
        };
        let packet = Frame::new(Kind::Info, 0, info.encode()).encode().unwrap();
        peer.write_all(&packet[..3]).unwrap();
        peer.write_all(&packet[3..]).unwrap();
        assert_eq!(receive(&mut peer).kind, Kind::Hello);
        peer
    }

    fn send_sample(stream: &mut TcpStream, vbus_uv: i32) {
        let batch = SampleBatch {
            rate: 2,
            samples: vec![Sample {
                t_ms: 1200,
                vbus_uv,
                ibus_ua: -2_000_000,
                flags: 1,
            }],
        };
        stream
            .write_all(
                &Frame::new(Kind::Samples, 1, batch.encode().unwrap())
                    .encode()
                    .unwrap(),
            )
            .unwrap();
    }

    #[test]
    fn identities_survive_refresh_and_persistence() {
        let mut fleet = Fleet::idle(Context::default()).unwrap();
        fleet.found_usb(vec!["A".into(), "B".into()]);
        let a = fleet.add(Target::usb("A"), String::new());
        fleet.devices[a].alias = "左边".into();
        fleet.devices[a].reverse = true;
        fleet.devices[a].target.source = Source::Shared;
        fleet.devices[a].target.phone_control = true;
        fleet.found_usb(vec!["B".into(), "A".into()]);
        assert_eq!(fleet.devices.len(), 2);
        assert_ne!(fleet.devices[0].target.port, fleet.devices[1].target.port);
        assert_eq!(fleet.devices[0].title(), "左边");
        let stored = fleet.devices[0].persist();
        fleet.found_usb(vec!["B".into(), "B".into()]);
        assert!(!fleet.devices.iter().any(|s| s.present));
        assert!(!fleet.error.is_empty());
        fleet.remove(0);
        fleet.restore(&stored);
        assert_eq!(fleet.devices[1].title(), "左边");
        assert!(fleet.devices[1].reverse);
        assert_eq!(fleet.devices[1].target.source, Source::Usb);
        assert!(!fleet.devices[1].target.phone_control);
        assert!(Target::network("0.0.0.0", 47820).is_none());
        assert!(Target::network("127.0.0.1", 0).is_none());
        assert_eq!(Target::network("::1", 47820).unwrap().key(), "[::1]:47820");
    }

    #[test]
    fn automatic_stop_writes_until_trigger_and_keeps_sampling() {
        use crate::gui::history::{CsvSource, read_log};
        use crate::gui::record::StopRule;
        let mut fleet = Fleet::idle(Context::default()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = Target::network("127.0.0.1", listener.local_addr().unwrap().port()).unwrap();
        let id = fleet.add(target, String::new());
        fleet.focus(id, true);
        let mut peer = accept(&listener);
        let file = std::env::temp_dir().join(format!("powerz-stop-{}.pzl", std::process::id()));
        let backend = &fleet.devices[id].backend;
        backend.send(Command::Record(Some((
            file.clone(),
            StopRule {
                enabled: true,
                seconds: 1,
                ..Default::default()
            },
        ))));
        wait_for(|| lock(&backend.live).panel.record.is_some());
        let samples = [
            (0, 0),
            (500, -700000),
            (1000, -30000),
            (1500, 0),
            (2000, -40000),
            (2500, 500000),
        ]
        .map(|(t_ms, ibus_ua)| Sample {
            t_ms,
            vbus_uv: 5000000,
            ibus_ua,
            flags: 1,
        });
        let frame = Frame::new(
            Kind::Samples,
            1,
            SampleBatch {
                rate: 0,
                samples: samples.to_vec(),
            }
            .encode()
            .unwrap(),
        );
        peer.write_all(&frame.encode().unwrap()).unwrap();
        wait_for(|| lock(&backend.live).panel.auto_saved);
        {
            let live = lock(&backend.live);
            assert!(live.panel.online());
            assert!(live.panel.record.is_none());
            assert_eq!(live.history.latest(), Some(samples[5]));
        }
        let mut recorded = Vec::new();
        read_log(&file, |frame| {
            if frame.kind == Kind::Samples {
                recorded.extend(SampleBatch::decode(&frame.payload).unwrap().samples);
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(recorded, samples[..5]);
        let csv = file.with_extension("csv");
        CsvSource::Recording(file.clone(), Some((0.5, 1.)))
            .write(&csv, false)
            .unwrap();
        let text = std::fs::read_to_string(&csv).unwrap();
        assert_eq!(text.lines().count(), 3);
        assert!(text.contains("0.500,5.000000,-0.700000,3.500000"));
        backend.send(Command::Rate(1));
        assert_eq!(receive(&mut peer).kind, Kind::SetRate);
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_file(&csv).unwrap();
    }

    #[test]
    fn two_sessions_route_commands_record_and_reconnect_independently() {
        let ctx = Context::default();
        let mut fleet = Fleet::idle(ctx.clone()).unwrap();
        let bind = || TcpListener::bind("127.0.0.1:0").unwrap();
        let (left, right) = (bind(), bind());
        let mut add = |listener: &TcpListener| {
            let target =
                Target::network("127.0.0.1", listener.local_addr().unwrap().port()).unwrap();
            let i = fleet.add(target, String::new());
            fleet.focus(i, true);
            i
        };
        let (a, b) = (add(&left), add(&right));
        let (mut first, mut second) = (accept(&left), accept(&right));
        assert_eq!(fleet.next_online(), Some(a));
        fleet.focus(a, true);
        assert_eq!(fleet.next_online(), Some(b));
        let base = std::env::temp_dir().join(format!("powerz-link-test-{}", std::process::id()));
        let log = base.with_extension("pzl");
        let csv = base.with_extension("csv");
        fleet.devices[a].backend.send(Command::Rate(3));
        fleet.devices[b].backend.send(Command::Trigger(vec![1]));
        let one = receive(&mut first);
        let two = receive(&mut second);
        assert_eq!((one.kind, one.payload), (Kind::SetRate, vec![3]));
        assert_eq!((two.kind, two.payload), (Kind::TriggerCommand, vec![1]));
        fleet.devices[a]
            .backend
            .send(Command::Record(Some((log.clone(), Default::default()))));
        wait_for(|| lock(&fleet.devices[a].backend.live).panel.record.is_some());
        send_sample(&mut first, 5_000_000);
        send_sample(&mut second, 9_000_000);
        wait_for(|| {
            fleet
                .devices
                .iter()
                .all(|s| lock(&s.backend.live).history.latest().is_some())
        });
        fleet.devices[a].restart();
        wait_for(|| {
            fleet.devices[a].poll(&ctx, true);
            !fleet.devices[a].restarting
        });
        let reconnected = accept(&left);
        assert_eq!(
            lock(&fleet.devices[a].backend.live).panel.saved.as_ref(),
            Some(&log)
        );
        assert!(
            lock(&fleet.devices[a].backend.live)
                .history
                .latest()
                .is_none()
        );
        let mut library = fleet.reader();
        library.open(log.clone());
        wait_for(|| {
            library.poll();
            library.opened.is_some()
        });
        assert_eq!(
            lock(&library.opened.as_ref().unwrap().1)
                .history
                .latest()
                .unwrap()
                .vbus_uv,
            5_000_000
        );
        export_csv(&log, &csv, false).unwrap();
        assert!(
            std::fs::read_to_string(&csv)
                .unwrap()
                .contains("0.000,5.000000,-2.000000,10.000000")
        );
        std::fs::remove_file(log).unwrap();
        std::fs::remove_file(csv).unwrap();
        drop(reconnected);
        wait_for(|| !lock(&fleet.devices[a].backend.live).panel.online());
        fleet.devices[a].backend.send(Command::Trigger(vec![1]));
        let mut recovered = accept(&left);
        fleet.devices[a].backend.send(Command::Rate(1));
        assert_eq!(receive(&mut recovered).kind, Kind::SetRate);
        fleet.devices[a].stop();
        wait_for(|| !fleet.devices[a].backend.running());
        assert_eq!(fleet.next_online(), Some(b));
        fleet.focus(a, true);
        let _again = accept(&left);
        assert_eq!(
            lock(&fleet.devices[b].backend.live)
                .history
                .latest()
                .unwrap()
                .vbus_uv,
            9_000_000
        );
        fleet.devices[b].backend.send(Command::Rate(0));
        assert_eq!(receive(&mut second).payload, vec![0]);
    }
}
