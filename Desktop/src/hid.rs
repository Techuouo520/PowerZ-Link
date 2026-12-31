use km003c_lib::adc::AdcDataSimple;
use km003c_lib::{Attribute, AttributeSet, Packet};

use crate::meter::MeterError;

#[cfg(not(windows))]
pub struct HidMeter(km003c_lib::KM003C);

#[cfg(not(windows))]
impl HidMeter {
    pub async fn open(serial: Option<String>) -> Result<Self, MeterError> {
        use km003c_lib::{DeviceConfig, DeviceSelector, KM003C};
        let mut config = DeviceConfig::hid().skip_reset();
        if let Some(serial) = serial {
            config = config.select(DeviceSelector::SerialNumber(serial));
        }
        KM003C::new(config).await.map(Self).map_err(usb)
    }

    pub async fn enable_pd(&mut self) -> Result<(), MeterError> {
        self.0.enable_pd_monitor().await.map_err(usb)
    }

    async fn request(&mut self, attribute: Attribute) -> Result<Packet, MeterError> {
        self.0
            .request_data(AttributeSet::single(attribute))
            .await
            .map_err(usb)
    }
}

#[cfg(windows)]
pub struct HidMeter {
    device: std::sync::Arc<std::sync::Mutex<hidapi::HidDevice>>,
    seq: u8,
}

#[cfg(windows)]
impl HidMeter {
    pub async fn open(serial: Option<String>) -> Result<Self, MeterError> {
        use km003c_lib::device::{PID, VID};
        tokio::task::spawn_blocking(move || {
            let api = hidapi::HidApi::new().map_err(usb)?;
            let device = match serial {
                Some(id) => api.open_serial(VID, PID, &id),
                None => api.open(VID, PID),
            }
            .map_err(usb)?;
            Ok(Self {
                device: std::sync::Arc::new(std::sync::Mutex::new(device)),
                seq: 0,
            })
        })
        .await
        .map_err(usb)?
    }

    async fn exchange(&mut self, packet: Packet) -> Result<Packet, MeterError> {
        use bytes::Bytes;
        use km003c_lib::RawPacket;
        let device = self.device.clone();
        let id = self.seq;
        self.seq = id.wrapping_add(1);
        let command = Bytes::from(packet.to_raw_packet(id).map_err(usb)?);
        let mut output = [0u8; 65];
        // Windows requires a leading zero report ID for unnumbered reports.
        output
            .get_mut(1..=command.len())
            .ok_or_else(|| usb("HID 命令过长"))?
            .copy_from_slice(&command);
        tokio::task::spawn_blocking(move || {
            let device = device.lock().map_err(|_| usb("HID 已关闭"))?;
            if device.write(&output).map_err(usb)? != output.len() {
                return Err(usb("HID 命令未写完"));
            }
            let mut input = [0u8; 64];
            for _ in 0..4 {
                let n = device.read_timeout(&mut input, 800).map_err(usb)?;
                if n < 4 {
                    return Err(usb("HID 无响应"));
                }
                if input[1] != id {
                    continue;
                }
                tracing::trace!("HID RX {:02X?}", &input[..n]);
                let raw = RawPacket::try_from(Bytes::copy_from_slice(&input[..n])).map_err(usb)?;
                return Packet::try_from(raw).map_err(usb);
            }
            Err(usb("HID 响应序号不匹配"))
        })
        .await
        .map_err(usb)?
    }

    async fn request(&mut self, attribute: Attribute) -> Result<Packet, MeterError> {
        self.exchange(Packet::GetData {
            attributes: AttributeSet::single(attribute),
        })
        .await
    }
}

impl HidMeter {
    pub async fn adc(&mut self) -> Result<AdcDataSimple, MeterError> {
        self.request(Attribute::Adc)
            .await?
            .get_adc()
            .cloned()
            .ok_or_else(|| usb("HID 没有返回采样"))
    }

    pub async fn pd(&mut self) -> Result<Packet, MeterError> {
        self.request(Attribute::PdPacket).await
    }
}

fn usb(err: impl std::fmt::Display) -> MeterError {
    MeterError::Usb(err.to_string())
}
