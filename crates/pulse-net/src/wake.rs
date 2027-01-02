//! Sending magic packets (Wake-on-LAN): which networks they go out on, and
//! sending them. A sleeping computer has no address, so they are broadcasts;
//! they leave only when somebody clicked "Wake".

use crate::interfaces::{self, Nic};
use pulse_core::model::{CheckKind, Device};
use pulse_core::wol::{Mac, PORT};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

/// Sent so many times (a packet may get lost), so far apart.
pub const REPEATS: u32 = 3;
pub const PAUSE: Duration = Duration::from_millis(300);

/// One way out of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// What the user reads: the interface.
    pub name: String,
    pub source: Ipv4Addr,
    pub to: Vec<SocketAddr>,
}

/// Where the packets for `d` go: out of every interface with a network (or
/// only the device's own, if it has one), to everybody there. A device in a
/// network behind a router is also tried at that network's broadcast address.
pub fn ways(d: &Device, nics: &[Nic]) -> Result<Vec<Way>, String> {
    let ip = d.address.trim().parse::<Ipv4Addr>().ok();
    if let Some(ip) = ip.filter(Ipv4Addr::is_loopback) {
        // Simulated on this computer: it listens on the port it answers on,
        // and nothing goes out.
        let port = d.checks.iter().find_map(|c| match c.kind {
            CheckKind::Tcp { port } => Some(port),
            CheckKind::Agent { port, .. } => port,
            _ => None,
        });
        return Ok(vec![Way {
            name: "this computer".into(),
            source: Ipv4Addr::LOCALHOST,
            to: vec![SocketAddr::from((ip, port.unwrap_or(PORT)))],
        }]);
    }
    let own = d.interface.trim();
    // /31 and /32 (VPNs) have nobody to broadcast to.
    let lans: Vec<&Nic> = interfaces::lan(nics)
        .filter(|n| n.prefix < 31 && (own.is_empty() || n.name == own))
        .collect();
    if lans.is_empty() {
        return Err(if own.is_empty() {
            "this computer has no network to send it on".into()
        } else {
            format!("interface {own} is down or missing")
        });
    }
    let here = ip.is_some_and(|ip| nics.iter().any(|n| !n.loopback && n.net().contains(ip)));
    Ok(lans
        .into_iter()
        .map(|n| {
            let mut to = vec![n.broadcast_addr(), Ipv4Addr::BROADCAST];
            if let (Some(ip), false) = (ip, here) {
                let [a, b, c, _] = ip.octets();
                to.push(Ipv4Addr::new(a, b, c, 255));
            }
            to.dedup();
            Way {
                name: n.name.clone(),
                source: n.ip,
                to: to
                    .into_iter()
                    .map(|a| SocketAddr::from((a, PORT)))
                    .collect(),
            }
        })
        .collect())
}

/// Sends the packets. The interfaces they left on, and how many they were;
/// an error if none got out.
pub async fn send(mac: Mac, ways: &[Way]) -> Result<(Vec<String>, u64), String> {
    let packet = mac.magic_packet();
    let mut names: Vec<String> = Vec::new();
    let mut sent = 0;
    let mut error = String::from("nothing to send it on");
    for i in 0..REPEATS {
        if i > 0 {
            tokio::time::sleep(PAUSE).await;
        }
        for w in ways {
            let sock = match crate::udp::bind(w.source, 0, false) {
                Ok(s) => s,
                Err(e) => {
                    error = format!("{}: {e}", w.name);
                    continue;
                }
            };
            for to in &w.to {
                match sock.send_to(&packet, to).await {
                    Ok(_) => {
                        sent += 1;
                        if !names.contains(&w.name) {
                            names.push(w.name.clone());
                        }
                    }
                    Err(e) => error = format!("{}: {e}", w.name),
                }
            }
        }
    }
    if sent == 0 {
        Err(error)
    } else {
        Ok((names, sent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nic(name: &str, ip: [u8; 4], prefix: u8) -> Nic {
        Nic {
            name: name.into(),
            ip: Ipv4Addr::from(ip),
            prefix,
            broadcast: None,
            up: true,
            loopback: ip[0] == 127,
        }
    }

    fn device(address: &str, interface: &str) -> Device {
        Device {
            address: address.into(),
            interface: interface.into(),
            ..Device::default()
        }
    }

    fn all(w: &[Way]) -> Vec<String> {
        w.iter()
            .flat_map(|w| w.to.iter().map(|t| format!("{} {t}", w.name)))
            .collect()
    }

    #[test]
    fn out_of_every_network_and_only_the_chosen_one() {
        let mut nics = vec![
            nic("en0", [10, 0, 0, 5], 24),
            nic("en1", [192, 168, 4, 5], 16),
            nic("utun3", [10, 9, 0, 1], 32),
            nic("lo0", [127, 0, 0, 1], 8),
        ];
        let w = ways(&device("10.0.0.9", ""), &nics).unwrap();
        assert_eq!(
            all(&w),
            [
                "en0 10.0.0.255:9",
                "en0 255.255.255.255:9",
                "en1 192.168.255.255:9",
                "en1 255.255.255.255:9",
            ]
        );
        assert_eq!(w[1].source, Ipv4Addr::new(192, 168, 4, 5));
        // By name: nothing known about its network.
        assert_eq!(
            all(&ways(&device("media.local", ""), &nics).unwrap()).len(),
            4
        );
        let w = ways(&device("10.0.0.9", "en1"), &nics).unwrap();
        assert_eq!(all(&w).len(), 2);
        // Behind a router.
        let w = ways(&device("172.16.3.9", "en0"), &nics).unwrap();
        assert_eq!(all(&w)[2], "en0 172.16.3.255:9");
        nics[0].up = false;
        let e = ways(&device("10.0.0.9", "en0"), &nics).unwrap_err();
        assert!(e.contains("en0 is down"), "{e}");
        assert!(ways(&device("10.0.0.9", ""), &[]).is_err());
    }

    #[test]
    fn nothing_leaves_this_computer_for_a_simulated_device() {
        let nics = [nic("en0", [10, 0, 0, 5], 24)];
        let mut d = device("127.0.0.1", "");
        d.checks.push(pulse_core::Check {
            kind: CheckKind::Tcp { port: 4711 },
            ..Default::default()
        });
        assert_eq!(
            all(&ways(&d, &nics).unwrap()),
            ["this computer 127.0.0.1:4711"]
        );
    }

    #[tokio::test]
    async fn the_packet_is_repeated_and_a_dead_way_does_not_stop_the_others() {
        let l = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let way = |source: [u8; 4]| Way {
            name: format!("if{}", source[0]),
            source: Ipv4Addr::from(source),
            to: vec![l.local_addr().unwrap()],
        };
        let mac = Mac([2, 1, 2, 3, 4, 5]);
        // 192.0.2.1 is no address of this computer: cannot be bound.
        let (names, sent) = send(mac, &[way([192, 0, 2, 1]), way([127, 0, 0, 1])])
            .await
            .unwrap();
        assert_eq!((names, sent), (vec!["if127".to_string()], 3));
        let mut buf = [0u8; 200];
        for _ in 0..REPEATS {
            let n = l.recv(&mut buf).await.unwrap();
            assert_eq!(Mac::of_magic_packet(&buf[..n]), Some(mac));
        }
        let e = send(mac, &[way([192, 0, 2, 1])]).await.unwrap_err();
        assert!(e.starts_with("if192: "), "{e}");
    }
}
