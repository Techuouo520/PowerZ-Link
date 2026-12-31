#![allow(dead_code)]

use std::io;

use tokio::io::{AsyncRead, AsyncReadExt};

pub const MAGIC: [u8; 2] = *b"PZ";
pub const VERSION: u8 = 1;
pub const HEADER_LEN: usize = 8;
pub const MAX_PAYLOAD: usize = 65_000;
pub const MAX_NAME: usize = 60;
pub const MAX_TEXT: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("数据太短")]
    Short,
    #[error("帧头标识不对")]
    Magic,
    #[error("协议版本 {0} 不支持")]
    Version(u8),
    #[error("未知帧类型 0x{0:02X}")]
    Kind(u8),
    #[error("帧内容过大：{0} 字节")]
    TooLarge(usize),
    #[error("帧内容不完整")]
    Malformed,
    #[error("IO 错误：{0}")]
    Io(#[from] io::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Hello = 0x01,
    SetRate = 0x02,
    Ping = 0x03,
    TriggerCommand = 0x04,
    Info = 0x81,
    Samples = 0x82,
    Status = 0x83,
    Pong = 0x84,
    Telemetry = 0x85,
    PdStatus = 0x86,
    PdEvents = 0x87,
    TriggerState = 0x8B,
    TriggerPdo = 0x8C,
    TriggerLog = 0x8D,
}

impl TryFrom<u8> for Kind {
    type Error = ProtoError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x01 => Ok(Kind::Hello),
            0x02 => Ok(Kind::SetRate),
            0x03 => Ok(Kind::Ping),
            0x04 => Ok(Kind::TriggerCommand),
            0x81 => Ok(Kind::Info),
            0x82 => Ok(Kind::Samples),
            0x83 => Ok(Kind::Status),
            0x84 => Ok(Kind::Pong),
            0x85 => Ok(Kind::Telemetry),
            0x86 => Ok(Kind::PdStatus),
            0x87 => Ok(Kind::PdEvents),
            0x8B => Ok(Kind::TriggerState),
            0x8C => Ok(Kind::TriggerPdo),
            0x8D => Ok(Kind::TriggerLog),
            other => Err(ProtoError::Kind(other)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub kind: Kind,
    pub seq: u16,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(kind: Kind, seq: u16, payload: Vec<u8>) -> Self {
        Frame { kind, seq, payload }
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtoError> {
        if self.payload.len() > MAX_PAYLOAD {
            return Err(ProtoError::TooLarge(self.payload.len()));
        }
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len());
        out.extend_from_slice(&MAGIC);
        out.push(VERSION);
        out.push(self.kind as u8);
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&(self.payload.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Frame, ProtoError> {
        if bytes.len() < HEADER_LEN {
            return Err(ProtoError::Short);
        }
        if bytes[0..2] != MAGIC {
            return Err(ProtoError::Magic);
        }
        if bytes[2] != VERSION {
            return Err(ProtoError::Version(bytes[2]));
        }
        let kind = Kind::try_from(bytes[3])?;
        let seq = u16::from_le_bytes([bytes[4], bytes[5]]);
        let len = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        if bytes.len() != HEADER_LEN + len {
            return Err(ProtoError::Malformed);
        }
        Ok(Frame {
            kind,
            seq,
            payload: bytes[HEADER_LEN..].to_vec(),
        })
    }
}

pub async fn read_frame<R>(reader: &mut R) -> Result<Option<Frame>, ProtoError>
where
    R: AsyncRead + Unpin,
{
    let mut header = [0u8; HEADER_LEN];
    let first = reader.read(&mut header[..1]).await?;
    if first == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut header[1..]).await?;
    if header[0..2] != MAGIC {
        return Err(ProtoError::Magic);
    }
    if header[2] != VERSION {
        return Err(ProtoError::Version(header[2]));
    }
    let kind = Kind::try_from(header[3])?;
    let seq = u16::from_le_bytes([header[4], header[5]]);
    let len = u16::from_le_bytes([header[6], header[7]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(ProtoError::TooLarge(len));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).await?;
    Ok(Some(Frame { kind, seq, payload }))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub name: String,
    pub firmware: String,
    pub rate: u8,
    pub mode: u8,
    pub connected: bool,
}

impl Info {
    pub fn encode(&self) -> Vec<u8> {
        let name = truncate_utf8(&self.name, MAX_NAME).as_bytes();
        let name_len = name.len();
        let firmware = truncate_utf8(&self.firmware, MAX_TEXT).as_bytes();
        let firmware_len = firmware.len();
        let mut out = Vec::with_capacity(4 + name_len + firmware_len);
        out.push(self.rate);
        out.push(self.mode);
        out.push(u8::from(self.connected));
        out.push(name_len as u8);
        out.extend_from_slice(&name[..name_len]);
        out.push(firmware_len as u8);
        out.extend_from_slice(&firmware[..firmware_len]);
        out
    }

    pub fn decode(payload: &[u8]) -> Result<Info, ProtoError> {
        if payload.len() < 4 {
            return Err(ProtoError::Short);
        }
        let rate = payload[0];
        let mode = payload[1];
        let connected = payload[2] != 0;
        let name_len = payload[3] as usize;
        let name_start: usize = 4;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or(ProtoError::Malformed)?;
        if payload.len() < name_end + 1 {
            return Err(ProtoError::Malformed);
        }
        let name = String::from_utf8_lossy(&payload[name_start..name_end]).into_owned();
        let firmware_len = payload[name_end] as usize;
        let firmware_start = name_end + 1;
        let firmware_end = firmware_start
            .checked_add(firmware_len)
            .ok_or(ProtoError::Malformed)?;
        if payload.len() < firmware_end {
            return Err(ProtoError::Malformed);
        }
        let firmware = String::from_utf8_lossy(&payload[firmware_start..firmware_end]).into_owned();
        Ok(Info {
            name,
            firmware,
            rate,
            mode,
            connected,
        })
    }
}

pub const STATE_OK: u8 = 0;
pub const STATE_WAITING: u8 = 1;
pub const STATE_RECONNECTING: u8 = 2;
pub const STATE_UNSUPPORTED: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: u8,
    pub text: String,
}

impl Status {
    pub fn ok(text: impl Into<String>) -> Self {
        Status {
            state: STATE_OK,
            text: text.into(),
        }
    }

    pub fn waiting(text: impl Into<String>) -> Self {
        Status {
            state: STATE_WAITING,
            text: text.into(),
        }
    }

    pub fn reconnecting(text: impl Into<String>) -> Self {
        Status {
            state: STATE_RECONNECTING,
            text: text.into(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let text = truncate_utf8(&self.text, MAX_TEXT).as_bytes();
        let len = text.len();
        let mut out = Vec::with_capacity(1 + len);
        out.push(self.state);
        out.extend_from_slice(text);
        out
    }

    pub fn decode(payload: &[u8]) -> Result<Status, ProtoError> {
        if payload.is_empty() {
            return Err(ProtoError::Short);
        }
        Ok(Status {
            state: payload[0],
            text: String::from_utf8_lossy(&payload[1..]).into_owned(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub t_ms: u32,
    pub vbus_uv: i32,
    pub ibus_ua: i32,
    pub flags: u16,
}

pub const SAMPLE_BYTES: usize = 16;
pub const FLAG_STREAM: u16 = 1;
pub const FLAG_HID: u16 = 2;

pub fn truncate_utf8(value: &str, max: usize) -> &str {
    if value.len() <= max {
        return value;
    }
    let mut end = max;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleBatch {
    pub rate: u8,
    pub samples: Vec<Sample>,
}

impl SampleBatch {
    pub fn encode(&self) -> Result<Vec<u8>, ProtoError> {
        let count = self.samples.len().min(4000);
        if count > u16::MAX as usize {
            return Err(ProtoError::TooLarge(count));
        }
        let mut out = Vec::with_capacity(3 + count * SAMPLE_BYTES);
        out.push(self.rate);
        out.extend_from_slice(&(count as u16).to_le_bytes());
        for s in self.samples.iter().take(count) {
            out.extend_from_slice(&s.t_ms.to_le_bytes());
            out.extend_from_slice(&s.vbus_uv.to_le_bytes());
            out.extend_from_slice(&s.ibus_ua.to_le_bytes());
            out.extend_from_slice(&s.flags.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        Ok(out)
    }

    pub fn decode(payload: &[u8]) -> Result<SampleBatch, ProtoError> {
        if payload.len() < 3 {
            return Err(ProtoError::Short);
        }
        let rate = payload[0];
        let count = u16::from_le_bytes([payload[1], payload[2]]) as usize;
        let expect = 3 + count * SAMPLE_BYTES;
        if payload.len() != expect {
            return Err(ProtoError::Malformed);
        }
        let mut samples = Vec::with_capacity(count);
        for chunk in payload[3..].as_chunks::<SAMPLE_BYTES>().0 {
            let t_ms = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let vbus_uv = i32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let ibus_ua = i32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
            let flags = u16::from_le_bytes([chunk[12], chunk[13]]);
            samples.push(Sample {
                t_ms,
                vbus_uv,
                ibus_ua,
                flags,
            });
        }
        Ok(SampleBatch { rate, samples })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Telemetry {
    pub t_ms: u32,
    pub temp_c_x100: i16,
    pub temp_valid: bool,
}

impl Telemetry {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8);
        out.extend_from_slice(&self.t_ms.to_le_bytes());
        out.extend_from_slice(&self.temp_c_x100.to_le_bytes());
        out.push(u8::from(self.temp_valid));
        out.push(0);
        out
    }

    pub fn decode(payload: &[u8]) -> Result<Telemetry, ProtoError> {
        if payload.len() != 8 {
            return Err(ProtoError::Malformed);
        }
        Ok(Telemetry {
            t_ms: u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
            temp_c_x100: i16::from_le_bytes([payload[4], payload[5]]),
            temp_valid: payload[6] != 0,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PdStatus {
    pub t_ms: u32,
    pub vbus_mv: u16,
    pub ibus_ma: i16,
    pub cc1_mv: u16,
    pub cc2_mv: u16,
}

impl PdStatus {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(14);
        out.extend_from_slice(&self.t_ms.to_le_bytes());
        out.extend_from_slice(&self.vbus_mv.to_le_bytes());
        out.extend_from_slice(&self.ibus_ma.to_le_bytes());
        out.extend_from_slice(&self.cc1_mv.to_le_bytes());
        out.extend_from_slice(&self.cc2_mv.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    pub fn decode(payload: &[u8]) -> Result<PdStatus, ProtoError> {
        if !matches!(payload.len(), 12 | 14) {
            return Err(ProtoError::Malformed);
        }
        Ok(PdStatus {
            t_ms: u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
            vbus_mv: u16::from_le_bytes([payload[4], payload[5]]),
            ibus_ma: i16::from_le_bytes([payload[6], payload[7]]),
            cc1_mv: u16::from_le_bytes([payload[8], payload[9]]),
            cc2_mv: u16::from_le_bytes([payload[10], payload[11]]),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdRecord {
    pub t_ms: u32,
    pub kind: u8,
    pub sop: u8,
    pub message_type: u8,
    pub text: String,
    pub raw: Vec<u8>,
}

pub const PD_KIND_CONNECT: u8 = 0;
pub const PD_KIND_DISCONNECT: u8 = 1;
pub const PD_KIND_MESSAGE: u8 = 2;
pub const PD_KIND_ERROR: u8 = 3;
pub const PD_KIND_CHUNK: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdEventBatch {
    pub records: Vec<PdRecord>,
}

impl PdEventBatch {
    pub fn encode(&self) -> Result<Vec<u8>, ProtoError> {
        let count = self.records.len().min(16);
        if count > u8::MAX as usize {
            return Err(ProtoError::TooLarge(count));
        }
        let mut out = Vec::new();
        out.push(count as u8);
        for record in self.records.iter().take(count) {
            let text = truncate_utf8(&record.text, 120).as_bytes();
            let raw = &record.raw[..record.raw.len().min(255)];
            out.extend_from_slice(&record.t_ms.to_le_bytes());
            out.push(record.kind);
            out.push(record.sop);
            out.push(record.message_type);
            out.push(text.len() as u8);
            out.extend_from_slice(text);
            out.push(raw.len() as u8);
            out.extend_from_slice(raw);
        }
        Ok(out)
    }

    pub fn decode(payload: &[u8]) -> Result<PdEventBatch, ProtoError> {
        if payload.is_empty() {
            return Err(ProtoError::Short);
        }
        let count = payload[0] as usize;
        let mut records = Vec::with_capacity(count);
        let mut offset = 1;
        for _ in 0..count {
            if payload.len() < offset + 8 {
                return Err(ProtoError::Malformed);
            }
            let t_ms = u32::from_le_bytes([
                payload[offset],
                payload[offset + 1],
                payload[offset + 2],
                payload[offset + 3],
            ]);
            let kind = payload[offset + 4];
            let sop = payload[offset + 5];
            let message_type = payload[offset + 6];
            let text_len = payload[offset + 7] as usize;
            offset += 8;
            if payload.len() < offset + text_len + 1 {
                return Err(ProtoError::Malformed);
            }
            let text = String::from_utf8_lossy(&payload[offset..offset + text_len]).into_owned();
            offset += text_len;
            let raw_len = payload[offset] as usize;
            offset += 1;
            if payload.len() < offset + raw_len {
                return Err(ProtoError::Malformed);
            }
            let raw = payload[offset..offset + raw_len].to_vec();
            offset += raw_len;
            records.push(PdRecord {
                t_ms,
                kind,
                sop,
                message_type,
                text,
                raw,
            });
        }
        if offset != payload.len() {
            return Err(ProtoError::Malformed);
        }
        Ok(PdEventBatch { records })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerPdoInfo {
    pub index: u8,
    pub kind: u8,
    pub min_mv: u16,
    pub max_mv: u16,
    pub max_ma: u16,
}

pub const TRIGGER_KIND_FIXED: u8 = 0;
pub const TRIGGER_KIND_PPS: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerPdoList {
    pub pdos: Vec<TriggerPdoInfo>,
}

impl TriggerPdoList {
    pub fn encode(&self) -> Vec<u8> {
        let count = self.pdos.len().min(16);
        let mut out = Vec::with_capacity(1 + count * 8);
        out.push(count as u8);
        for pdo in self.pdos.iter().take(count) {
            out.push(pdo.index);
            out.push(pdo.kind);
            out.extend_from_slice(&pdo.min_mv.to_le_bytes());
            out.extend_from_slice(&pdo.max_mv.to_le_bytes());
            out.extend_from_slice(&pdo.max_ma.to_le_bytes());
        }
        out
    }

    pub fn decode(payload: &[u8]) -> Result<TriggerPdoList, ProtoError> {
        if payload.is_empty() {
            return Err(ProtoError::Short);
        }
        let count = payload[0] as usize;
        if payload.len() != 1 + count * 8 {
            return Err(ProtoError::Malformed);
        }
        let mut pdos = Vec::with_capacity(count);
        for index in 0..count {
            let offset = 1 + index * 8;
            pdos.push(TriggerPdoInfo {
                index: payload[offset],
                kind: payload[offset + 1],
                min_mv: u16::from_le_bytes([payload[offset + 2], payload[offset + 3]]),
                max_mv: u16::from_le_bytes([payload[offset + 4], payload[offset + 5]]),
                max_ma: u16::from_le_bytes([payload[offset + 6], payload[offset + 7]]),
            });
        }
        Ok(TriggerPdoList { pdos })
    }
}

pub const TRIGGER_STATE_IDLE: u8 = 0;
pub const TRIGGER_STATE_OPENING: u8 = 1;
pub const TRIGGER_STATE_READY: u8 = 2;
pub const TRIGGER_STATE_ERROR: u8 = 3;
pub const TRIGGER_STATE_REQUESTED: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerStateInfo {
    pub state: u8,
    pub text: String,
}

impl TriggerStateInfo {
    pub fn encode(&self) -> Vec<u8> {
        let text = truncate_utf8(&self.text, MAX_TEXT).as_bytes();
        let mut out = Vec::with_capacity(1 + text.len());
        out.push(self.state);
        out.extend_from_slice(text);
        out
    }

    pub fn decode(payload: &[u8]) -> Result<TriggerStateInfo, ProtoError> {
        if payload.is_empty() {
            return Err(ProtoError::Short);
        }
        Ok(TriggerStateInfo {
            state: payload[0],
            text: String::from_utf8_lossy(&payload[1..]).into_owned(),
        })
    }
}

pub fn ping_payload(value: u64) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}

pub fn parse_ping(payload: &[u8]) -> Result<u64, ProtoError> {
    if payload.len() != 8 {
        return Err(ProtoError::Malformed);
    }
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(payload);
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip() {
        let frame = Frame::new(Kind::Ping, 7, ping_payload(42));
        let bytes = frame.encode().expect("encode");
        assert_eq!(bytes.len(), HEADER_LEN + 8);
        let back = Frame::decode(&bytes).expect("decode");
        assert_eq!(back.kind, Kind::Ping);
        assert_eq!(back.seq, 7);
        assert_eq!(parse_ping(&back.payload).expect("ping"), 42);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = Frame::new(Kind::Ping, 0, ping_payload(1))
            .encode()
            .expect("encode");
        bytes[0] = b'X';
        assert!(matches!(Frame::decode(&bytes), Err(ProtoError::Magic)));
    }

    #[test]
    fn info_roundtrip() {
        let info = Info {
            name: "测试机".to_string(),
            firmware: "1.9.9".to_string(),
            rate: 2,
            mode: 0,
            connected: true,
        };
        let back = Info::decode(&info.encode()).expect("decode");
        assert_eq!(back, info);
    }

    #[test]
    fn status_roundtrip() {
        let status = Status::reconnecting("仪表未连接，正在重试");
        let back = Status::decode(&status.encode()).expect("decode");
        assert_eq!(back, status);
    }

    #[test]
    fn batch_roundtrip() {
        let batch = SampleBatch {
            rate: 3,
            samples: vec![
                Sample {
                    t_ms: 10,
                    vbus_uv: 5_000_000,
                    ibus_ua: -1_234_000,
                    flags: FLAG_STREAM,
                },
                Sample {
                    t_ms: 11,
                    vbus_uv: 4_900_000,
                    ibus_ua: 2_000_000,
                    flags: FLAG_STREAM,
                },
            ],
        };
        let back = SampleBatch::decode(&batch.encode().expect("encode")).expect("decode");
        assert_eq!(back, batch);
    }

    #[test]
    fn batch_rejects_truncated_payload() {
        let batch = SampleBatch {
            rate: 0,
            samples: vec![Sample {
                t_ms: 1,
                vbus_uv: 2,
                ibus_ua: 3,
                flags: 0,
            }],
        };
        let mut bytes = batch.encode().expect("encode");
        bytes.pop();
        assert!(matches!(
            SampleBatch::decode(&bytes),
            Err(ProtoError::Malformed)
        ));
    }

    #[test]
    fn truncates_on_char_boundary() {
        assert_eq!(truncate_utf8("中文名字", 4), "中");
        assert_eq!(truncate_utf8("中文名字", 6), "中文");
        assert_eq!(truncate_utf8("abc", 10), "abc");
    }

    #[test]
    fn telemetry_roundtrip() {
        let value = Telemetry {
            t_ms: 1234,
            temp_c_x100: 3140,
            temp_valid: true,
        };
        assert_eq!(Telemetry::decode(&value.encode()).expect("decode"), value);
    }

    #[test]
    fn pd_status_roundtrip() {
        let value = PdStatus {
            t_ms: 99,
            vbus_mv: 5000,
            ibus_ma: -1200,
            cc1_mv: 3300,
            cc2_mv: 0,
        };
        let payload = value.encode();
        assert_eq!(PdStatus::decode(&payload).expect("decode"), value);
        assert_eq!(PdStatus::decode(&payload[..12]).expect("compact"), value);
        assert!(PdStatus::decode(&payload[..13]).is_err());
    }

    #[test]
    fn pd_events_roundtrip() {
        let batch = PdEventBatch {
            records: vec![
                PdRecord {
                    t_ms: 10,
                    kind: PD_KIND_MESSAGE,
                    sop: 1,
                    message_type: 1,
                    text: "Source_Capabilities: 5V/3A".to_string(),
                    raw: vec![0x11, 0x22, 0x33],
                },
                PdRecord {
                    t_ms: 20,
                    kind: PD_KIND_CONNECT,
                    sop: 0,
                    message_type: 0,
                    text: "PD 连接".to_string(),
                    raw: vec![],
                },
            ],
        };
        let back = PdEventBatch::decode(&batch.encode().expect("encode")).expect("decode");
        assert_eq!(back, batch);
    }

    #[test]
    fn trigger_pdos_roundtrip() {
        let list = TriggerPdoList {
            pdos: vec![
                TriggerPdoInfo {
                    index: 1,
                    kind: TRIGGER_KIND_FIXED,
                    min_mv: 5000,
                    max_mv: 5000,
                    max_ma: 3000,
                },
                TriggerPdoInfo {
                    index: 2,
                    kind: TRIGGER_KIND_PPS,
                    min_mv: 3300,
                    max_mv: 11000,
                    max_ma: 6100,
                },
            ],
        };
        let back = TriggerPdoList::decode(&list.encode()).expect("decode");
        assert_eq!(back, list);
    }

    #[test]
    fn trigger_state_roundtrip() {
        let state = TriggerStateInfo {
            state: TRIGGER_STATE_READY,
            text: "PD 诱骗已就绪".to_string(),
        };
        let back = TriggerStateInfo::decode(&state.encode()).expect("decode");
        assert_eq!(back, state);
    }
}
