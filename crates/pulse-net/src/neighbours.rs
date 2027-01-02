//! This computer's table of neighbours (ARP): the MAC addresses of the
//! devices it talked to in its own networks. Only read, without
//! administrator rights; nothing is sent. Blocks for a moment: call it from
//! a thread of its own.

use pulse_core::wol::{neighbours, Mac};
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};

#[cfg(target_os = "linux")]
pub fn table() -> Vec<(Ipv4Addr, Mac)> {
    std::fs::read_to_string("/proc/net/arp")
        .map(|t| neighbours(&t))
        .unwrap_or_default()
}

/// From the system's own tool.
#[cfg(not(target_os = "linux"))]
pub fn table() -> Vec<(Ipv4Addr, Mac)> {
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("arp");
        c.arg("-a");
        c
    } else {
        // Without names: asking for them takes long.
        let mut c = std::process::Command::new("/usr/sbin/arp");
        c.arg("-an");
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window.
        c.creation_flags(0x0800_0000);
    }
    c.stdin(std::process::Stdio::null())
        .output()
        .map(|o| neighbours(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

/// The MAC address at `address` (IP or host name) in `table`.
pub fn mac_of(address: &str, table: &[(Ipv4Addr, Mac)]) -> Option<Mac> {
    let address = address.trim();
    if address.is_empty() {
        return None;
    }
    let ips: Vec<IpAddr> = match address.parse() {
        Ok(ip) => vec![ip],
        Err(_) => (address, 0)
            .to_socket_addrs()
            .ok()?
            .map(|a| a.ip())
            .collect(),
    };
    table
        .iter()
        .find(|(ip, _)| ips.contains(&IpAddr::V4(*ip)))
        .map(|(_, m)| *m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_can_be_read_and_searched() {
        // Whatever is in it here: real devices only.
        for (ip, mac) in table() {
            assert_eq!(Mac::parse(&mac.to_string()), Some(mac), "{ip}");
        }
        let m = Mac([0, 1, 2, 3, 4, 5]);
        let t = [(Ipv4Addr::LOCALHOST, m)];
        assert_eq!(mac_of(" 127.0.0.1 ", &t), Some(m));
        assert_eq!(mac_of("localhost", &t), Some(m));
        assert_eq!(mac_of("127.0.0.2", &t), None);
        assert_eq!(mac_of("", &t), None);
    }
}
