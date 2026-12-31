use std::sync::Arc;

use tokio::net::UdpSocket;
use tokio::sync::watch;
use tracing::{debug, warn};

use crate::config::Config;
use crate::protocol::Info;

const MAGIC: [u8; 4] = *b"PZDS";
const VERSION: u8 = 1;
const KIND_REQUEST: u8 = 1;
const KIND_RESPONSE: u8 = 2;
const MAX_PACKET: usize = 256;

pub fn request(nonce: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
    out.push(KIND_REQUEST);
    out.extend_from_slice(&nonce.to_le_bytes());
    out
}

pub fn parse_request(packet: &[u8]) -> Option<u32> {
    if packet.len() != 10
        || packet[0..4] != MAGIC
        || packet[4] != VERSION
        || packet[5] != KIND_REQUEST
    {
        return None;
    }
    Some(u32::from_le_bytes([
        packet[6], packet[7], packet[8], packet[9],
    ]))
}

pub fn response(nonce: u32, tcp_port: u16, info: &Info) -> Vec<u8> {
    let name = crate::protocol::truncate_utf8(&info.name, 60).as_bytes();
    let name_len = name.len();
    let mut out = Vec::with_capacity(16 + name_len);
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
    out.push(KIND_RESPONSE);
    out.extend_from_slice(&nonce.to_le_bytes());
    out.extend_from_slice(&tcp_port.to_le_bytes());
    out.push(info.rate);
    out.push(info.mode);
    out.push(u8::from(info.connected));
    out.push(name_len as u8);
    out.extend_from_slice(&name[..name_len]);
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryResponse {
    pub nonce: u32,
    pub tcp_port: u16,
    pub rate: u8,
    pub mode: u8,
    pub connected: bool,
    pub name: String,
}

pub fn parse_response(packet: &[u8]) -> Option<DiscoveryResponse> {
    if packet.len() < 16
        || packet[0..4] != MAGIC
        || packet[4] != VERSION
        || packet[5] != KIND_RESPONSE
    {
        return None;
    }
    let nonce = u32::from_le_bytes([packet[6], packet[7], packet[8], packet[9]]);
    let tcp_port = u16::from_le_bytes([packet[10], packet[11]]);
    let rate = packet[12];
    let mode = packet[13];
    let connected = packet[14] != 0;
    let name_len = packet[15] as usize;
    if packet.len() < 16 + name_len {
        return None;
    }
    let name = String::from_utf8_lossy(&packet[16..16 + name_len]).into_owned();
    Some(DiscoveryResponse {
        nonce,
        tcp_port,
        rate,
        mode,
        connected,
        name,
    })
}

pub async fn run(
    cfg: Arc<Config>,
    info_rx: watch::Receiver<Info>,
    mut shutdown: watch::Receiver<bool>,
) {
    let socket = match UdpSocket::bind((cfg.bind, cfg.discovery_port)).await {
        Ok(socket) => socket,
        Err(err) => {
            warn!("UDP 发现端口 {} 绑定失败：{err}", cfg.discovery_port);
            return;
        }
    };
    if let Err(err) = socket.set_broadcast(true) {
        warn!("UDP 广播开关设置失败：{err}");
    }
    debug!("UDP 发现在 {}:{} 监听", cfg.bind, cfg.discovery_port);
    let mut buf = [0u8; MAX_PACKET];
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            result = socket.recv_from(&mut buf) => {
                let (len, peer) = match result {
                    Ok(value) => value,
                    Err(err) => {
                        debug!("UDP 接收失败：{err}");
                        continue;
                    }
                };
                let Some(nonce) = parse_request(&buf[..len]) else {
                    continue;
                };
                let info = info_rx.borrow().clone();
                let packet = response(nonce, cfg.port, &info);
                if let Err(err) = socket.send_to(&packet, peer).await {
                    debug!("UDP 回复 {peer} 失败：{err}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_roundtrip() {
        let nonce = 0x1234_5678;
        let info = Info {
            name: "桌面机".to_string(),
            firmware: "1.9.9".to_string(),
            rate: 2,
            mode: 0,
            connected: true,
        };
        let packet = response(nonce, 47820, &info);
        let parsed = parse_response(&packet).expect("response");
        assert_eq!(parsed.nonce, nonce);
        assert_eq!(parsed.tcp_port, 47820);
        assert_eq!(parsed.name, "桌面机");
        assert_eq!(parsed.rate, 2);
        assert_eq!(parsed.mode, 0);
        assert!(parsed.connected);
    }

    #[test]
    fn discovery_request_roundtrip() {
        let packet = request(9);
        assert_eq!(parse_request(&packet), Some(9));
    }
}
