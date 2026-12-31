pub mod config;
pub mod discovery;
pub mod hid;
pub mod meter;
pub mod protocol;
pub mod server;
pub mod trigger;

pub async fn meter_serials() -> std::io::Result<Vec<String>> {
    use km003c_lib::device::{PID, VID};
    let devices = nusb::list_devices().await.map_err(std::io::Error::other)?;
    let mut ids: Vec<_> = devices
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
        .map(|d| d.serial_number().unwrap_or_default().trim().to_owned())
        .collect();
    ids.sort();
    Ok(ids)
}
