use std::time::{Duration, Instant};

use powerz_link::protocol::{
    PD_KIND_CONNECT, PD_KIND_DISCONNECT, PD_KIND_MESSAGE, PdRecord, TRIGGER_STATE_ERROR,
    TRIGGER_STATE_IDLE, TRIGGER_STATE_OPENING,
};

use crate::gui::backend::Panel;

const QUERY: &[u8] = b"\x04pd data=018F1001A000FF";
const TIMEOUT: Duration = Duration::from_secs(7);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    header: u16,
    objects: [u32; 7],
}

impl Identity {
    pub fn decode(event: &PdRecord) -> Option<Self> {
        if event.sop != 1 || event.kind != PD_KIND_MESSAGE || event.message_type != 15 {
            return None;
        }
        let raw = &event.raw;
        let header = u16::from_le_bytes(raw.get(..2)?.try_into().ok()?);
        let count = usize::from((header >> 12) & 7);
        let legacy = (header >> 6) & 3 == 1;
        if header & 0x801f != 15 || count < if legacy { 4 } else { 5 } || raw.len() < 2 + 4 * count
        {
            return None;
        }
        let mut objects = [0; 7];
        for (dst, word) in objects
            .iter_mut()
            .zip(raw[2..2 + count * 4].as_chunks::<4>().0)
        {
            *dst = u32::from_le_bytes(*word);
        }
        // Structured PD SID, Discover Identity ACK, passive or active cable.
        if objects[0] & 0xffff80df != 0xff008041 || !matches!((objects[1] >> 27) & 7, 3 | 4) {
            return None;
        }
        Some(Self { header, objects })
    }

    fn count(self) -> usize {
        usize::from((self.header >> 12) & 7)
    }
    fn legacy(self) -> bool {
        (self.header >> 6) & 3 == 1
    }
    fn active(self) -> bool {
        (self.objects[1] >> 27) & 7 == 4
    }
    fn cable(self) -> u32 {
        self.objects[if self.count() == 4 { 3 } else { 4 }]
    }
    fn product(self) -> Option<u32> {
        (self.count() >= 5).then_some(self.objects[3])
    }
    fn current(self) -> &'static str {
        match (self.cable() >> 5) & 3 {
            1 => "3 A",
            2 => "5 A",
            _ => "未声明",
        }
    }
    fn max_voltage(self) -> Option<u8> {
        ((self.header >> 6) & 3 == 2)
            .then_some([20, 30, 40, 50][((self.cable() >> 9) & 3) as usize])
    }
    fn connector(self) -> &'static str {
        match (self.cable() >> 18) & 3 {
            0 if self.legacy() => "Type-C ↔ Type-A",
            1 if self.legacy() => "Type-C ↔ Type-B",
            2 => "Type-C ↔ Type-C",
            3 => "固定线缆",
            _ => "未声明",
        }
    }
    fn cable_type(self) -> &'static str {
        if self.active() {
            "主动线缆"
        } else {
            "被动线缆"
        }
    }

    fn speed(self) -> &'static str {
        match self.cable() & 7 {
            0 => "USB 2.0",
            1 => "USB 3.2 Gen 1",
            2 => "USB 3.2 Gen 2",
            3 if !self.legacy() => "USB4 Gen 3",
            4 if !self.legacy() => "USB4 Gen 4",
            _ => "未声明",
        }
    }
    pub fn fields(self) -> [(&'static str, String); 4] {
        let vid = self.objects[1] & 65535;
        let rating = match self.max_voltage() {
            Some(v) => format!("{v} V   /   {}", self.current()),
            None => self.current().to_owned(),
        };
        [
            ("类型", self.cable_type().into()),
            ("额定", rating),
            ("速率", self.speed().into()),
            match self.product() {
                Some(p) => ("VID / PID", format!("{vid:04X}  /  {:04X}", p >> 16)),
                None => ("VID", format!("{vid:04X}")),
            },
        ]
    }

    pub fn hex(self) -> String {
        self.header
            .to_le_bytes()
            .into_iter()
            .chain(
                self.objects
                    .into_iter()
                    .take(self.count())
                    .flat_map(u32::to_le_bytes),
            )
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn electrical(self) -> Vec<(&'static str, String)> {
        let vdo = self.cable();
        let latency = match (vdo >> 13) & 15 {
            1 => "< 10 ns".to_string(),
            n @ 2..=7 => format!("{}–{} ns", (n - 1) * 10, n * 10),
            8 => "> 70 ns".to_string(),
            _ => "未声明".into(),
        };
        let mut rows = vec![
            ("线缆类型", self.cable_type().into()),
            ("连接器", self.connector().into()),
            (
                "最高电压",
                self.max_voltage()
                    .map_or_else(|| "未声明".into(), |v| format!("{v} V")),
            ),
            ("电流能力", self.current().into()),
            ("传输等级", self.speed().into()),
            ("线缆延迟", latency),
            (
                "端接方式",
                match (vdo >> 11) & 3 {
                    0 if !self.active() => "无需 VCONN",
                    1 if !self.active() => "需要 VCONN",
                    2 if self.active() => "单端主动",
                    3 if self.active() => "双端主动",
                    _ => "未声明",
                }
                .into(),
            ),
            ("VDM 模式支持", yes_no(self.objects[1] & (1 << 26) != 0)),
        ];
        if self.active() || self.legacy() {
            rows.push(("VBUS 直通", yes_no(vdo & 16 != 0)));
            rows.push(("SOP″ 控制器", yes_no(vdo & 8 != 0)));
        }
        if self.active() && !self.legacy() {
            rows.push((
                "SBU",
                match (vdo >> 7) & 3 {
                    0 => "被动",
                    1 => "主动",
                    _ => "不支持",
                }
                .into(),
            ));
            if self.count() >= 6 {
                let v = self.objects[5];
                rows.push((
                    "传输介质",
                    if v & (1 << 10) != 0 {
                        "光纤"
                    } else {
                        "铜缆"
                    }
                    .into(),
                ));
                rows.push((
                    "有源器件",
                    if v & (1 << 9) != 0 {
                        "Retimer"
                    } else {
                        "Redriver"
                    }
                    .into(),
                ));
                rows.push(("USB4 支持", yes_no(v & (1 << 8) == 0)));
                rows.push((
                    "数据通道",
                    if v & 8 != 0 { "双通道" } else { "单通道" }.into(),
                ));
            }
        }
        rows
    }

    pub fn identification(self) -> Vec<(&'static str, String)> {
        let vdo = self.cable();
        let xid = self.objects[2];
        let svdm = match ((self.objects[0] >> 13) & 3, (self.objects[0] >> 11) & 3) {
            (0, 0) => "1.0",
            (1, 0) => "2.0",
            (1, 1) => "2.1",
            _ => "未识别",
        };
        let rev = ["1.0", "2.0", "3.x", "未识别"][((self.header >> 6) & 3) as usize];
        let mut rows = vec![
            ("厂商 ID", format!("0x{:04X}", self.objects[1] & 0xffff)),
            (
                "产品 ID",
                self.product()
                    .map_or_else(|| "未声明".into(), |p| format!("0x{:04X}", p >> 16)),
            ),
            (
                "bcdDevice",
                self.product()
                    .map_or_else(|| "未声明".into(), |p| format!("0x{:04X}", p & 65535)),
            ),
            (
                "认证 XID",
                if xid == 0 {
                    "未声明".into()
                } else {
                    format!("0x{xid:08X}")
                },
            ),
            (
                "硬件 / 固件",
                format!("0x{:X}   /   0x{:X}", vdo >> 28, (vdo >> 24) & 15),
            ),
            ("报文版本", format!("PD {rev}   /   SVDM {svdm}")),
            ("消息 ID", format!("{}", (self.header >> 9) & 7)),
            ("Cable VDO", format!("0x{vdo:08X}")),
        ];
        if !self.legacy() {
            rows.push((
                "VDO 版本",
                match (vdo >> 21) & 7 {
                    0 => "1.0".to_owned(),
                    3 => "1.3".to_owned(),
                    n => format!("编码 {n}"),
                },
            ));
        }
        if self.active() && !self.legacy() && self.count() >= 6 {
            rows.push(("Cable VDO 2", format!("0x{:08X}", self.objects[5])));
        }
        rows
    }
}

fn yes_no(value: bool) -> String {
    if value { "是" } else { "否" }.into()
}

#[derive(Clone, Copy, Default, Debug)]
pub struct CableFeed {
    latest: Option<Identity>,
    sequence: u64,
    attached: bool,
}

impl CableFeed {
    pub fn observe(&mut self, row: &PdRecord) {
        match row.kind {
            PD_KIND_CONNECT => {
                self.latest = None;
                self.attached = true;
            }
            PD_KIND_DISCONNECT => self.attached = false,
            _ => {
                if let Some(identity) = Identity::decode(row) {
                    self.sequence = self.sequence.wrapping_add(1);
                    self.latest = Some(identity);
                    self.attached = true;
                }
            }
        }
    }

    pub fn current(self) -> Option<Identity> {
        self.latest.filter(|_| self.attached)
    }
}

struct Pending {
    start: Instant,
    previous: u64,
    temporary: bool,
    ready: Option<Instant>,
    queried: bool,
    started_low: bool,
}

#[derive(Default)]
pub struct Reader {
    pending: Option<Pending>,
    closing: Option<Instant>,
    kept: Option<u64>,
    failed: Option<u64>,
    check_voltage: Option<Instant>,
}

impl Reader {
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.closing.is_some()
    }

    pub fn temporary(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.temporary) || self.closing.is_some()
    }

    pub fn result(&self, panel: &Panel) -> Option<Identity> {
        let feed = panel.cable;
        if !panel.online() || self.pending.is_some() || self.failed == Some(feed.sequence) {
            return None;
        }
        if self.kept == Some(feed.sequence) {
            feed.latest
        } else {
            feed.current()
        }
    }

    pub fn failed(&self, panel: &Panel) -> bool {
        self.failed == Some(panel.cable.sequence)
    }

    pub fn begin(&mut self, panel: &Panel, now: Instant) -> Option<Vec<u8>> {
        if !panel.online()
            || self.busy()
            || panel
                .trigger
                .as_ref()
                .is_some_and(|s| s.state == TRIGGER_STATE_OPENING)
            || (panel.active() && panel.cable.current().is_some())
        {
            return None;
        }
        let temporary = !panel.active();
        self.check_voltage = None;
        self.kept = None;
        self.failed = None;
        self.pending = Some(Pending {
            start: now,
            previous: panel.cable.sequence,
            temporary,
            ready: None,
            queried: !temporary,
            started_low: panel.pd.as_ref().is_some_and(|pd| pd.vbus_mv < 500),
        });
        // Never emulate a marker while identifying the physical cable.
        Some(if temporary {
            vec![0, 0, 0, 0]
        } else {
            QUERY.to_vec()
        })
    }

    pub fn remaining_voltage(&self, panel: &Panel, now: Instant) -> Option<f64> {
        if now.duration_since(self.check_voltage?) < Duration::from_secs(4)
            || !panel.online()
            || panel.trigger.as_ref()?.state != TRIGGER_STATE_IDLE
        {
            return None;
        }
        let mv = panel.pd.as_ref()?.vbus_mv;
        (mv >= 1000).then_some(f64::from(mv) / 1000.)
    }

    pub fn poll(&mut self, panel: &Panel, now: Instant) -> Option<Vec<u8>> {
        if !panel.online() {
            *self = Self::default();
            return None;
        }
        let state = panel
            .trigger
            .as_ref()
            .map_or(TRIGGER_STATE_IDLE, |s| s.state);
        if let Some(start) = self.check_voltage
            && self.closing.is_none()
            && (state != TRIGGER_STATE_IDLE
                || (now.duration_since(start) >= Duration::from_secs(4)
                    && panel.pd.as_ref().is_none_or(|p| p.vbus_mv < 1000)))
        {
            self.check_voltage = None;
        }
        if let Some(since) = self.closing {
            if matches!(state, TRIGGER_STATE_IDLE | TRIGGER_STATE_ERROR)
                || now.duration_since(since) > Duration::from_secs(3)
            {
                self.closing = None;
            }
            return None;
        }
        let read = self.pending.as_mut()?;
        let received = panel.cable.sequence != read.previous && panel.cable.latest.is_some();
        let elapsed = now.duration_since(read.start);
        if received
            && read.temporary
            && state == TRIGGER_STATE_OPENING
            && elapsed < Duration::from_millis(2500)
        {
            return None;
        }
        if received
            || elapsed >= TIMEOUT
            || (state == TRIGGER_STATE_ERROR && elapsed > Duration::from_millis(400))
        {
            let temporary = read.temporary;
            if temporary && read.started_low {
                self.check_voltage = Some(now);
            }
            self.pending = None;
            if received && temporary {
                self.kept = Some(panel.cable.sequence);
            } else if !received {
                self.failed = Some(panel.cable.sequence);
            }
            if temporary && !matches!(state, TRIGGER_STATE_IDLE | TRIGGER_STATE_ERROR) {
                self.closing = Some(now);
                return Some(vec![3]);
            }
        } else if !read.queried && panel.active() {
            let ready = read.ready.get_or_insert(now);
            if now.duration_since(*ready) >= Duration::from_millis(700) {
                read.queried = true;
                return Some(QUERY.to_vec());
            }
        }
        None
    }
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::gui::backend::Live;
    use powerz_link::protocol::{
        Frame, Info, Kind, PdEventBatch, TRIGGER_STATE_READY, TRIGGER_STATE_REQUESTED,
        TriggerStateInfo,
    };

    pub(crate) fn ack() -> PdRecord {
        PdRecord {
            t_ms: 100,
            kind: PD_KIND_MESSAGE,
            sop: 1,
            message_type: 15,
            text: "Data(VendorDefined)".into(),
            raw: vec![
                0x8f, 0x51, 0x41, 0xa0, 0, 0xff, 1, 0x2b, 0, 0x18, 0, 0, 0, 0, 0x47, 0x6d, 0x94,
                0x40, 0x40, 6, 10, 0,
            ],
        }
    }

    fn event(kind: u8) -> PdRecord {
        PdRecord {
            kind,
            raw: Vec::new(),
            sop: 0,
            message_type: 0,
            ..ack()
        }
    }

    fn panel(state: u8) -> Panel {
        Panel {
            connected: true,
            info: Some(Info {
                name: "KM003C".into(),
                firmware: "2.0.7".into(),
                rate: 2,
                mode: 0,
                connected: true,
            }),
            trigger: Some(TriggerStateInfo {
                state,
                text: String::new(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn details_preserve_wire_order_and_skip_reserved_flags() {
        let cable = Identity::decode(&ack()).unwrap();
        assert_eq!(
            cable.hex().replace(' ', ""),
            "8F5141A000FF012B001800000000476D944040060A00"
        );
        let ids = cable.identification();
        assert!(ids.contains(&("bcdDevice", "0x6D47".to_owned())));
        assert!(ids.contains(&("认证 XID", "未声明".to_owned())));
        assert!(ids.contains(&("Cable VDO", "0x000A0640".to_owned())));
        assert!(
            !cable
                .electrical()
                .iter()
                .any(|(key, _)| key.starts_with("VBUS 直通"))
        );
        let mut active = ack();
        active.raw[1] = 0x61;
        active.raw[9] = 0x20;
        active.raw[18] |= 0x10;
        active.raw.extend_from_slice(&[0x08, 0x06, 0, 0]);
        let marker = Identity::decode(&active).unwrap();
        assert!(
            marker
                .electrical()
                .contains(&("传输介质", "光纤".to_owned()))
        );
        assert!(
            marker
                .electrical()
                .contains(&("有源器件", "Retimer".to_owned()))
        );
        assert!(
            marker
                .electrical()
                .contains(&("VBUS 直通", "是".to_owned()))
        );
        let mut legacy = ack();
        legacy.raw[0] = 0x4f;
        legacy.raw[1] = 0x41;
        legacy.raw.drain(14..18);
        let marker = Identity::decode(&legacy).unwrap();
        assert!(marker.product().is_none());
        assert!(marker.max_voltage().is_none());
    }

    #[test]
    fn accepts_cable_identity_only() {
        let info = Identity::decode(&ack()).unwrap();
        let fields = info.fields();
        assert_eq!(fields[0].1, "被动线缆");
        assert_eq!(fields[1].1, "50 V   /   5 A");
        assert_eq!(fields[2].1, "USB 2.0");
        assert_eq!(fields[3].1, "2B01  /  4094");
        for size in 0..22 {
            let mut packet = ack();
            packet.raw.truncate(size);
            assert!(Identity::decode(&packet).is_none());
        }
        for (offset, byte) in [
            (1, 0x11),
            (1, 0xd1),
            (2, 1),
            (2, 0x81),
            (2, 0xc1),
            (3, 0x20),
            (4, 1),
            (9, 0x08),
        ] {
            let mut packet = ack();
            packet.raw[offset] = byte;
            assert!(Identity::decode(&packet).is_none());
        }
        assert!(Identity::decode(&PdRecord { sop: 0, ..ack() }).is_none());
    }

    #[test]
    fn temporary_close_keeps_only_the_current_read() {
        let mut live = Live {
            panel: panel(TRIGGER_STATE_IDLE),
            ..Live::default()
        };
        let mut reader = Reader::default();
        let now = Instant::now();
        assert_eq!(reader.begin(&live.panel, now), Some(vec![0, 0, 0, 0]));
        live.panel.trigger = panel(TRIGGER_STATE_OPENING).trigger;
        let payload = PdEventBatch {
            records: vec![event(PD_KIND_CONNECT), ack(), event(PD_KIND_DISCONNECT)],
        }
        .encode()
        .unwrap();
        live.ingest(&Frame::new(Kind::PdEvents, 0, payload))
            .unwrap();
        assert_eq!(reader.poll(&live.panel, now), None);
        live.panel.trigger = panel(TRIGGER_STATE_READY).trigger;
        assert_eq!(reader.poll(&live.panel, now), Some(vec![3]));
        live.panel.trigger = panel(TRIGGER_STATE_IDLE).trigger;
        assert_eq!(reader.poll(&live.panel, now), None);
        live.events.clear();
        assert_eq!(reader.result(&live.panel), Identity::decode(&ack()));
        let other = panel(TRIGGER_STATE_IDLE);
        assert!(reader.result(&other).is_none());
        assert_eq!(reader.begin(&live.panel, now), Some(vec![0, 0, 0, 0]));
        assert!(reader.result(&live.panel).is_none());
        live.panel.trigger = panel(TRIGGER_STATE_READY).trigger;
        assert_eq!(reader.poll(&live.panel, now), None);
        assert_eq!(
            reader.poll(&live.panel, now + Duration::from_secs(1)),
            Some(QUERY.to_vec())
        );
        assert_eq!(reader.poll(&live.panel, now + Duration::from_secs(2)), None);
        assert_eq!(reader.poll(&live.panel, now + TIMEOUT), Some(vec![3]));
        assert!(reader.failed(&live.panel));
        assert!(reader.result(&live.panel).is_none());
        live.panel.cable.observe(&event(PD_KIND_CONNECT));
        assert!(reader.result(&live.panel).is_none());
        live.panel.cable.observe(&ack());
        assert_eq!(reader.result(&live.panel), Identity::decode(&ack()));
        live.panel.cable.observe(&event(PD_KIND_DISCONNECT));
        assert!(reader.result(&live.panel).is_none());
    }

    #[test]
    fn serial_exit_does_not_imply_zero_voltage() {
        let mut reader = Reader::default();
        let mut p = panel(TRIGGER_STATE_IDLE);
        let now = Instant::now();
        p.pd = Some(powerz_link::protocol::PdStatus {
            t_ms: 100,
            vbus_mv: 5,
            ibus_ma: 0,
            cc1_mv: 0,
            cc2_mv: 0,
        });
        reader.begin(&p, now);
        p.trigger = panel(TRIGGER_STATE_READY).trigger;
        p.cable.observe(&ack());
        assert_eq!(reader.poll(&p, now), Some(vec![3]));
        p.trigger = panel(TRIGGER_STATE_IDLE).trigger;
        p.pd.as_mut().unwrap().vbus_mv = 4944;
        reader.poll(&p, now);
        assert_eq!(reader.remaining_voltage(&p, now), None);
        let later = now + Duration::from_secs(5);
        reader.poll(&p, later);
        assert_eq!(reader.remaining_voltage(&p, later), Some(4.944));
        p.pd.as_mut().unwrap().vbus_mv = 5;
        reader.poll(&p, later);
        assert!(reader.remaining_voltage(&p, later).is_none());
    }

    #[test]
    fn active_pps_is_not_reopened_or_closed() {
        let mut state = panel(TRIGGER_STATE_REQUESTED);
        let mut reader = Reader::default();
        let now = Instant::now();
        assert_eq!(reader.begin(&state, now), Some(QUERY.to_vec()));
        assert_eq!(reader.poll(&state, now + TIMEOUT), None);
        assert!(reader.failed(&state));
        assert_eq!(reader.begin(&state, now + TIMEOUT), Some(QUERY.to_vec()));
        state.cable.observe(&ack());
        assert_eq!(reader.poll(&state, now + TIMEOUT), None);
        assert!(reader.result(&state).is_some());
        assert!(reader.begin(&state, now + TIMEOUT).is_none());
        state.connected = false;
        assert!(reader.poll(&state, now + TIMEOUT).is_none());
        assert!(reader.result(&state).is_none());
    }
}
