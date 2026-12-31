use std::sync::Arc;
use std::time::{Duration, Instant};

use km003c_lib::uom::si::electric_current::{microampere, milliampere};
use km003c_lib::uom::si::electric_potential::{microvolt, millivolt};
use km003c_lib::uom::si::power::milliwatt;
use km003c_lib::uom::si::thermodynamic_temperature::degree_celsius;
use km003c_lib::usbpd::protocol_layer::message::Payload;
use km003c_lib::usbpd::protocol_layer::message::data::Data;
use km003c_lib::usbpd::protocol_layer::message::data::request::PowerSource;
use km003c_lib::usbpd::protocol_layer::message::data::source_capabilities::{
    Augmented, PowerDataObject,
};
use km003c_lib::{
    AdcQueueSample, Attribute, AttributeSet, DecodedPdEvent, DecodedPdMessage, DeviceConfig,
    DeviceSelector, GraphSampleRate, KM003C, PdEvent, PdEventData, PdSessionDecoder,
    PdStatus as DevicePdStatus,
};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use tracing::{debug, info, warn};

use crate::config::{Config, MeterMode, RATE_HID, rate_from_code, rate_hz};
use crate::hid::HidMeter;
use crate::protocol::{
    FLAG_HID, FLAG_STREAM, Info, PD_KIND_CHUNK, PD_KIND_CONNECT, PD_KIND_DISCONNECT, PD_KIND_ERROR,
    PD_KIND_MESSAGE, PdEventBatch, PdRecord, PdStatus, Sample, SampleBatch, Status, Telemetry,
};
use crate::server::Hub;

#[derive(Debug, thiserror::Error)]
pub enum MeterError {
    #[error("{0}")]
    Usb(String),
    #[error("切换采样率")]
    Restart,
    #[error("服务停止")]
    Shutdown,
}

#[derive(Clone, Default)]
struct Meta {
    firmware: String,
    serial: String,
}

pub async fn run(
    cfg: Arc<Config>,
    hub: Arc<Hub>,
    mut shutdown: watch::Receiver<bool>,
    mut rate_rx: watch::Receiver<u8>,
) {
    let start = Instant::now();
    let mut backoff = Duration::from_secs(1);
    loop {
        if *shutdown.borrow() {
            return;
        }
        let desired = *rate_rx.borrow();
        hub.set_status(Status::waiting("正在连接仪表"));
        let result = session(&cfg, &hub, start, desired, &mut rate_rx, &mut shutdown).await;
        let was_connected = hub.info.borrow().connected;
        match result {
            Ok(()) => return,
            Err(MeterError::Shutdown) => return,
            Err(MeterError::Restart) => {
                hub.set_status(Status::ok("正在切换采样率"));
                continue;
            }
            Err(err) => {
                hub.set_info(Info {
                    name: cfg.name.clone(),
                    firmware: String::new(),
                    rate: desired,
                    mode: 2,
                    connected: false,
                });
                if was_connected {
                    backoff = Duration::from_secs(1);
                } else {
                    backoff = (backoff * 2).min(Duration::from_secs(10));
                }
                hub.set_status(Status::reconnecting(if was_connected {
                    format!("仪表连接中断，{} 秒后重试", backoff.as_secs())
                } else {
                    format!("仪表还没连上，{} 秒后重试", backoff.as_secs())
                }));
                warn!("仪表连接失败：{err}");
            }
        }
        tokio::select! {
            _ = sleep(backoff) => {}
            _ = shutdown.changed() => return,
            changed = rate_rx.changed() => { if changed.is_err() { return; } }
        }
    }
}

async fn session(
    cfg: &Config,
    hub: &Hub,
    start: Instant,
    desired: u8,
    rate_rx: &mut watch::Receiver<u8>,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<(), MeterError> {
    let rate = rate_from_code(desired).unwrap_or(cfg.rate);
    if cfg.mode != MeterMode::Hid {
        match open_vendor(cfg, rate).await {
            Ok((mut device, meta)) => {
                if let Err(err) = device.enable_pd_monitor().await {
                    warn!("PD 监听开启失败：{err}");
                }
                hub.set_info(Info {
                    name: cfg.name.clone(),
                    firmware: meta.firmware,
                    rate: rate as u8,
                    mode: 0,
                    connected: true,
                });
                info!("仪表已连接：{}，{} SPS", meta.serial, rate_hz(rate as u8));
                hub.set_status(Status::ok("仪表已连接"));
                return vendor_stream(
                    hub,
                    start,
                    &mut device,
                    rate,
                    cfg.push_hz,
                    rate_rx,
                    shutdown,
                )
                .await;
            }
            Err(err) if cfg.mode == MeterMode::Vendor => return Err(err),
            Err(err) => warn!("USB 批量接口不可用：{err}，改用 HID 接口"),
        }
    }
    let mut device = timeout(Duration::from_secs(15), HidMeter::open(cfg.serial.clone()))
        .await
        .map_err(|_| MeterError::Usb("连接超时".to_string()))??;
    #[cfg(not(windows))]
    if let Err(err) = device.enable_pd().await {
        warn!("PD 监听开启失败：{err}");
    }
    let first = device.adc().await?;
    hub.set_info(Info {
        name: cfg.name.clone(),
        firmware: String::new(),
        rate: RATE_HID,
        mode: 1,
        connected: true,
    });
    info!("仪表已连接：HID");
    hub.set_status(Status::ok("仪表已连接"));
    hid_stream(hub, start, &mut device, first, rate_rx, shutdown).await
}

async fn open_vendor(cfg: &Config, rate: GraphSampleRate) -> Result<(KM003C, Meta), MeterError> {
    let mut config = DeviceConfig::vendor().skip_reset();
    if let Some(serial) = &cfg.serial {
        config = config.select(DeviceSelector::SerialNumber(serial.clone()));
    }
    let mut device = timeout(Duration::from_secs(15), KM003C::new(config))
        .await
        .map_err(|_| MeterError::Usb("连接超时".to_string()))?
        .map_err(|err| MeterError::Usb(err.to_string()))?;
    if !device.adcqueue_enabled() {
        return Err(MeterError::Usb("仪表没有开放高速流权限".to_string()));
    }
    device
        .start_graph_mode(rate)
        .await
        .map_err(|err| MeterError::Usb(err.to_string()))?;
    let meta = device
        .state()
        .map(|state| Meta {
            firmware: format!("{} {}", state.model(), state.firmware_version()),
            serial: state.info.serial_id.clone(),
        })
        .unwrap_or_default();
    Ok((device, meta))
}

async fn vendor_stream(
    hub: &Hub,
    start: Instant,
    device: &mut KM003C,
    rate: GraphSampleRate,
    push_hz: u32,
    rate_rx: &mut watch::Receiver<u8>,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<(), MeterError> {
    let interval = poll_interval(rate as u8);
    let push_interval = Duration::from_millis((1000 / push_hz.max(1)).max(1) as u64);
    let mut pending: Vec<Sample> = Vec::with_capacity(64);
    let mut last_push = Instant::now();
    let mut pd_decoder = PdSessionDecoder::new();
    let mut last_temp = Instant::now();
    let mut last_pd = Instant::now();
    loop {
        if *shutdown.borrow() {
            let _ = timeout(Duration::from_secs(1), device.stop_graph_mode()).await;
            return Err(MeterError::Shutdown);
        }
        if rate_rx.has_changed().unwrap_or(false) {
            let code = *rate_rx.borrow_and_update();
            if let Some(next) = rate_from_code(code)
                && next != rate
            {
                if !pending.is_empty() {
                    hub.publish(SampleBatch {
                        rate: rate as u8,
                        samples: std::mem::take(&mut pending),
                    });
                }
                info!("采样率切换到 {} SPS，重新打开仪表", rate_hz(code));
                return Err(MeterError::Restart);
            }
        }
        let packet = tokio::select! {
            _ = shutdown.changed() => {
                let _ = timeout(Duration::from_secs(1), device.stop_graph_mode()).await;
                return Err(MeterError::Shutdown);
            }
            result = device.request_data(AttributeSet::single(Attribute::AdcQueue)) => result.map_err(|err| MeterError::Usb(err.to_string()))?,
        };
        if let Some(queue) = packet.get_adc_queue() {
            pending.extend(build_stream_samples(start, &queue.samples, rate));
        }
        if !pending.is_empty() && (last_push.elapsed() >= push_interval || pending.len() >= 2000) {
            hub.publish(SampleBatch {
                rate: rate as u8,
                samples: std::mem::take(&mut pending),
            });
            last_push = Instant::now();
        }
        if last_temp.elapsed() >= Duration::from_secs(1) {
            last_temp = Instant::now();
            match device
                .request_data(AttributeSet::single(Attribute::Adc))
                .await
            {
                Ok(packet) => {
                    if let Some(adc) = packet.get_adc() {
                        publish_temperature(hub, start, adc.temperature.get::<degree_celsius>());
                    }
                }
                Err(err) => debug!("读取温度失败：{err}"),
            }
        }
        if last_pd.elapsed() >= Duration::from_millis(500) {
            last_pd = Instant::now();
            match device
                .request_data(AttributeSet::single(Attribute::PdPacket))
                .await
            {
                Ok(packet) => {
                    let now = elapsed_ms(start);
                    if let Some(status) = packet.get_pd_status() {
                        publish_pd_status(hub, now, status);
                    }
                    if let Some(stream) = packet.get_pd_events() {
                        publish_pd_status(hub, now, &stream.preamble);
                        let records = build_pd_records(&mut pd_decoder, &stream.events, now);
                        publish_pd_records(hub, records);
                    }
                }
                Err(err) => debug!("读取 PD 数据失败：{err}"),
            }
        }
        tokio::select! {
            _ = sleep(interval) => {}
            _ = shutdown.changed() => {
                let _ = timeout(Duration::from_secs(1), device.stop_graph_mode()).await;
                return Err(MeterError::Shutdown);
            }
        }
    }
}

async fn hid_stream(
    hub: &Hub,
    start: Instant,
    device: &mut HidMeter,
    mut reading: km003c_lib::adc::AdcDataSimple,
    rate_rx: &mut watch::Receiver<u8>,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<(), MeterError> {
    let mut pd_decoder = PdSessionDecoder::new();
    let mut last_temp = Instant::now();
    let mut last_pd = Instant::now();
    loop {
        if *shutdown.borrow() {
            return Err(MeterError::Shutdown);
        }
        if rate_rx.has_changed().unwrap_or(false) {
            let _ = rate_rx.borrow_and_update();
            debug!("HID 采样率固定");
        }
        let t_ms = elapsed_ms(start);
        let sample = Sample {
            t_ms,
            vbus_uv: to_i32(reading.vbus.get::<microvolt>()),
            ibus_ua: to_i32(reading.ibus.get::<microampere>()),
            flags: FLAG_HID,
        };
        hub.publish(SampleBatch {
            rate: RATE_HID,
            samples: vec![sample],
        });
        if last_temp.elapsed() >= Duration::from_secs(1) {
            last_temp = Instant::now();
            publish_temperature(hub, start, reading.temperature.get::<degree_celsius>());
        }
        if last_pd.elapsed() >= Duration::from_secs(1) {
            last_pd = Instant::now();
            match device.pd().await {
                Ok(packet) => {
                    let now = elapsed_ms(start);
                    if let Some(status) = packet.get_pd_status() {
                        publish_pd_status(hub, now, status);
                    }
                    if let Some(stream) = packet.get_pd_events() {
                        publish_pd_status(hub, now, &stream.preamble);
                        let records = build_pd_records(&mut pd_decoder, &stream.events, now);
                        publish_pd_records(hub, records);
                    }
                }
                Err(err) => debug!("读取 PD 数据失败：{err}"),
            }
        }
        tokio::select! {
            _ = sleep(Duration::from_millis(250)) => {}
            _ = shutdown.changed() => return Err(MeterError::Shutdown),
        }
        reading = device.adc().await?;
    }
}

fn publish_temperature(hub: &Hub, start: Instant, celsius: f64) {
    let valid = (-40.0..=150.0).contains(&celsius);
    let value = (celsius * 100.0)
        .round()
        .clamp(i16::MIN as f64, i16::MAX as f64) as i16;
    hub.publish_telemetry(Telemetry {
        t_ms: elapsed_ms(start),
        temp_c_x100: value,
        temp_valid: valid,
    });
}

fn publish_pd_status(hub: &Hub, now: u32, status: &DevicePdStatus) {
    hub.publish_pd_status(PdStatus {
        t_ms: now,
        vbus_mv: millivolt_value(status.vbus.get::<millivolt>()),
        ibus_ma: (status.ibus.get::<milliampere>())
            .round()
            .clamp(i16::MIN as f64, i16::MAX as f64) as i16,
        cc1_mv: millivolt_value(status.cc1.get::<millivolt>()),
        cc2_mv: millivolt_value(status.cc2.get::<millivolt>()),
    });
}

fn millivolt_value(value: f64) -> u16 {
    value.round().clamp(0.0, u16::MAX as f64) as u16
}

fn publish_pd_records(hub: &Hub, records: Vec<PdRecord>) {
    for chunk in records.chunks(16) {
        hub.publish_pd_events(PdEventBatch {
            records: chunk.to_vec(),
        });
    }
}

fn build_pd_records(decoder: &mut PdSessionDecoder, events: &[PdEvent], now: u32) -> Vec<PdRecord> {
    let mut records = Vec::with_capacity(events.len());
    for event in events {
        let decoded = decoder.decode_event(event);
        let (kind, text, raw, sop, message_type) = match (&decoded, &event.data) {
            (DecodedPdEvent::Connect { .. }, _) => {
                (PD_KIND_CONNECT, "PD 连接".to_string(), Vec::new(), 0, 0)
            }
            (DecodedPdEvent::Disconnect { .. }, _) => {
                (PD_KIND_DISCONNECT, "PD 断开".to_string(), Vec::new(), 0, 0)
            }
            (DecodedPdEvent::Message(message), PdEventData::PdMessage { sop, wire_data }) => {
                let message_type = wire_data
                    .get(0..2)
                    .map(|bytes| (u16::from_le_bytes([bytes[0], bytes[1]]) & 0x1F) as u8)
                    .unwrap_or(0);
                (
                    PD_KIND_MESSAGE,
                    summarize_pd_message(message),
                    wire_data.clone(),
                    *sop,
                    message_type,
                )
            }
            (DecodedPdEvent::Chunk(chunk), PdEventData::PdMessage { sop, wire_data }) => (
                PD_KIND_CHUNK,
                format!("分块消息 {:?} {:?}", chunk.message_type, chunk.state),
                wire_data.clone(),
                *sop,
                chunk.message_type as u8,
            ),
            (DecodedPdEvent::Error(error), PdEventData::PdMessage { sop, wire_data }) => (
                PD_KIND_ERROR,
                format!("解析失败：{}", error.error),
                wire_data.clone(),
                *sop,
                0,
            ),
            _ => (PD_KIND_ERROR, "未知 PD 事件".to_string(), Vec::new(), 0, 0),
        };
        records.push(PdRecord {
            t_ms: now,
            kind,
            sop,
            message_type,
            text,
            raw,
        });
    }
    records
}

fn summarize_pd_message(message: &DecodedPdMessage) -> String {
    let type_name = format!("{:?}", message.message.header.message_type());
    match &message.message.payload {
        Some(Payload::Data(Data::SourceCapabilities(capabilities))) => {
            let pdos = capabilities
                .pdos()
                .iter()
                .filter(|pdo| !pdo.is_zero_padding())
                .map(format_pdo)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{type_name}: {pdos}")
        }
        Some(Payload::Data(Data::Request(request))) => {
            format!("{type_name}: {}", format_request(request))
        }
        _ => type_name,
    }
}

fn format_pdo(pdo: &PowerDataObject) -> String {
    match pdo {
        PowerDataObject::FixedSupply(supply) => format!(
            "{:.1}V/{:.2}A",
            supply.voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_current().get::<milliampere>() as f64 / 1000.0
        ),
        PowerDataObject::Battery(supply) => format!(
            "{:.1}-{:.1}V/{:.0}W",
            supply.min_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_power().get::<milliwatt>() as f64 / 1000.0
        ),
        PowerDataObject::VariableSupply(supply) => format!(
            "{:.1}-{:.1}V/{:.2}A",
            supply.min_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_current().get::<milliampere>() as f64 / 1000.0
        ),
        PowerDataObject::Augmented(Augmented::Spr(supply)) => format!(
            "PPS {:.1}-{:.1}V/{:.2}A",
            supply.min_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_current().get::<milliampere>() as f64 / 1000.0
        ),
        PowerDataObject::Augmented(Augmented::Epr(supply)) => format!(
            "EPR {:.1}-{:.1}V/{:.0}W",
            supply.min_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.max_voltage().get::<millivolt>() as f64 / 1000.0,
            supply.pd_power().get::<milliwatt>() as f64 / 1000.0
        ),
        _ => "未知 PDO".to_string(),
    }
}

fn format_request(request: &PowerSource) -> String {
    match request {
        PowerSource::FixedVariableSupply(value) => format!(
            "位置 {}，{:.2}A/最大 {:.2}A",
            value.object_position(),
            value.operating_current().get::<milliampere>() as f64 / 1000.0,
            value.max_operating_current().get::<milliampere>() as f64 / 1000.0
        ),
        PowerSource::Battery(value) => format!(
            "位置 {}，{:.2}W",
            value.object_position(),
            value.operating_power().get::<milliwatt>() as f64 / 1000.0
        ),
        PowerSource::Pps(value) => format!(
            "位置 {}，{:.2}V/{:.2}A",
            value.object_position(),
            value.output_voltage().get::<millivolt>() as f64 / 1000.0,
            value.operating_current().get::<milliampere>() as f64 / 1000.0
        ),
        PowerSource::Avs(value) => format!(
            "位置 {}，{:.2}V/{:.2}A",
            value.object_position(),
            value.output_voltage().get::<millivolt>() as f64 / 1000.0,
            value.operating_current().get::<milliampere>() as f64 / 1000.0
        ),
        PowerSource::EprRequest(value) => format!("位置 {}（EPR）", value.object_position()),
        PowerSource::Unknown(value) => format!("位置 {}", value.object_position()),
    }
}

fn build_stream_samples(
    start: Instant,
    samples: &[AdcQueueSample],
    rate: GraphSampleRate,
) -> Vec<Sample> {
    if samples.is_empty() {
        return Vec::new();
    }
    let rate_code = rate as u8;
    let step = (1000 / rate_hz(rate_code).max(1)).max(1);
    let now = elapsed_ms(start);
    let count = samples.len() as u32;
    samples
        .iter()
        .enumerate()
        .map(|(index, sample)| {
            let offset = (count - 1 - index as u32).saturating_mul(step);
            Sample {
                t_ms: now.saturating_sub(offset),
                vbus_uv: to_i32(sample.vbus.get::<microvolt>()),
                ibus_ua: to_i32(sample.ibus.get::<microampere>()),
                flags: FLAG_STREAM,
            }
        })
        .collect()
}

fn poll_interval(code: u8) -> Duration {
    let hz = rate_hz(code).max(1);
    Duration::from_millis((1000 / hz * 2).clamp(10, 250) as u64)
}

fn elapsed_ms(start: Instant) -> u32 {
    start.elapsed().as_millis().min(u32::MAX as u128) as u32
}

fn to_i32(value: f64) -> i32 {
    value.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use km003c_lib::uom::si::f64::Time;
    use km003c_lib::uom::si::time::millisecond;

    #[test]
    fn decodes_source_capabilities() {
        let wire = vec![0xA1, 0x11, 0x2C, 0x91, 0x01, 0x00];
        let event = PdEvent {
            timestamp: Time::new::<millisecond>(0.0),
            data: PdEventData::PdMessage {
                sop: 0,
                wire_data: wire.clone(),
            },
        };
        let mut decoder = PdSessionDecoder::new();
        let records = build_pd_records(&mut decoder, &[event], 10);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].kind, PD_KIND_MESSAGE);
        assert_eq!(records[0].sop, 0);
        assert_eq!(records[0].message_type, 1);
        assert!(
            records[0].text.contains("SourceCapabilities"),
            "{}",
            records[0].text
        );
        assert!(
            records[0].text.contains("5.0V/3.00A"),
            "{}",
            records[0].text
        );
        assert_eq!(records[0].raw, wire);
    }
}
