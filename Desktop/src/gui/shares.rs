use crate::gui::backend::lock;
use powerz_link::{config::DEFAULT_DISCOVERY_PORT, discovery, protocol::Info};
use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use tokio::{net::UdpSocket, sync::watch, task::JoinHandle};

type Meters = Arc<Mutex<BTreeMap<u16, watch::Receiver<Info>>>>;

#[derive(Default)]
struct Advertiser {
    meters: Meters,
    task: Option<JoinHandle<()>>,
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

#[derive(Clone, Default)]
pub struct Shares(Arc<tokio::sync::Mutex<Advertiser>>);

impl Shares {
    pub async fn add(&self, port: u16, info: watch::Receiver<Info>) -> io::Result<()> {
        let mut state = self.0.lock().await;
        lock(&state.meters).insert(port, info);
        if state.task.as_ref().is_none_or(|t| t.is_finished()) {
            let socket = UdpSocket::bind(SocketAddrV4::new(
                Ipv4Addr::UNSPECIFIED,
                DEFAULT_DISCOVERY_PORT,
            ))
            .await?;
            state.task = Some(tokio::spawn(advertise(socket, state.meters.clone())));
        }
        Ok(())
    }

    pub async fn remove(&self, port: u16) {
        let mut state = self.0.lock().await;
        let empty = {
            let mut meters = lock(&state.meters);
            meters.remove(&port);
            meters.is_empty()
        };
        if empty && let Some(task) = state.task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}

async fn advertise(socket: UdpSocket, meters: Meters) {
    let mut buf = [0; 256];
    while let Ok((n, peer)) = socket.recv_from(&mut buf).await {
        let Some(nonce) = discovery::parse_request(&buf[..n]) else {
            continue;
        };
        let replies: Vec<_> = lock(&meters)
            .iter()
            .map(|(&port, info)| discovery::response(nonce, port, &info.borrow()))
            .collect();
        for packet in replies {
            let _ = socket.send_to(&packet, peer).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::{Duration, timeout};
    #[tokio::test]
    async fn discovery_lists_each_shared_meter_once() {
        let mut state = Advertiser::default();
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        state.task = Some(tokio::spawn(advertise(socket, state.meters.clone())));
        let shares = Shares(Arc::new(tokio::sync::Mutex::new(state)));
        for port in [47820, 47822] {
            let (_, info) = watch::channel(Info {
                name: format!("Meter {port}"),
                firmware: String::new(),
                rate: 2,
                mode: 0,
                connected: true,
            });
            shares.add(port, info).await.unwrap();
        }
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.send_to(&discovery::request(99), addr).await.unwrap();
        let mut ports = Vec::new();
        let mut buf = [0; 256];
        for _ in 0..2 {
            let (n, _) = timeout(Duration::from_secs(2), client.recv_from(&mut buf))
                .await
                .unwrap()
                .unwrap();
            let response = discovery::parse_response(&buf[..n]).unwrap();
            assert_eq!(response.nonce, 99);
            ports.push(response.tcp_port);
        }
        ports.sort();
        assert_eq!(ports, [47820, 47822]);
        shares.remove(47820).await;
        assert!(shares.0.lock().await.task.is_some());
        shares.remove(47822).await;
        assert!(shares.0.lock().await.task.is_none());
    }
}
