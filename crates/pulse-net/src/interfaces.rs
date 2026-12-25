//! This computer's network interfaces (IPv4): which are up, their address,
//! net and broadcast address. Devices may name the interface to use.

use pulse_core::discovery::Net;
use std::net::Ipv4Addr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nic {
    pub name: String,
    pub ip: Ipv4Addr,
    pub prefix: u8,
    pub broadcast: Option<Ipv4Addr>,
    pub up: bool,
    pub loopback: bool,
}

impl Nic {
    pub fn net(&self) -> Net {
        Net {
            addr: self.ip,
            prefix: self.prefix,
        }
    }
    /// "en0 10.0.0.5/24".
    pub fn label(&self) -> String {
        format!("{} {}/{}", self.name, self.ip, self.prefix)
    }
    /// Where a broadcast on this interface goes (the directed broadcast).
    pub fn broadcast_addr(&self) -> Ipv4Addr {
        self.broadcast.unwrap_or_else(|| {
            let host = u32::MAX.checked_shr(u32::from(self.prefix)).unwrap_or(0);
            Ipv4Addr::from(u32::from(self.ip) | host)
        })
    }
}

/// The IPv4 interfaces with an address (loopback included, marked).
pub fn list() -> Vec<Nic> {
    let Ok(all) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut out: Vec<Nic> = all
        .into_iter()
        .filter_map(|i| match &i.addr {
            if_addrs::IfAddr::V4(a) => Some(Nic {
                up: i.is_oper_up() || i.is_loopback(),
                loopback: i.is_loopback(),
                name: i.name.clone(),
                ip: a.ip,
                prefix: a.prefixlen,
                broadcast: a.broadcast,
            }),
            if_addrs::IfAddr::V6(_) => None,
        })
        .collect();
    sort(&mut out);
    out
}

/// Networks with addresses given out first, then those where every device chose its own
/// (169.254.x.x, Dante without a DHCP server), loopback last.
fn sort(nics: &mut [Nic]) {
    nics.sort_by(|a, b| {
        let key = |n: &Nic| (n.loopback, n.ip.is_link_local());
        (key(a), &a.name).cmp(&(key(b), &b.name))
    });
}

/// The interface called `name` if it is up with an address.
pub fn find<'a>(nics: &'a [Nic], name: &str) -> Option<&'a Nic> {
    let name = name.trim();
    nics.iter().find(|n| n.name == name && n.up)
}

/// The interfaces broadcasts go out on (up, not loopback).
pub fn lan(nics: &[Nic]) -> impl Iterator<Item = &Nic> {
    nics.iter().filter(|n| n.up && !n.loopback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_is_listed_and_found() {
        let nics = list();
        assert!(nics.iter().any(|n| n.loopback), "{nics:?}");
        let lo = nics.iter().find(|n| n.loopback).unwrap();
        assert_eq!(find(&nics, &lo.name).map(|n| n.ip), Some(lo.ip));
        assert!(find(&nics, "no-such-interface").is_none());
    }

    #[test]
    fn networks_without_dhcp_come_after_the_others() {
        let nic = |name: &str, ip: [u8; 4]| Nic {
            name: name.into(),
            ip: Ipv4Addr::from(ip),
            prefix: 16,
            broadcast: None,
            up: true,
            loopback: ip[0] == 127,
        };
        let mut n = vec![
            nic("lo0", [127, 0, 0, 1]),
            nic("en1", [169, 254, 7, 9]),
            nic("en5", [10, 0, 0, 5]),
        ];
        sort(&mut n);
        let names: Vec<_> = lan(&n).map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["en5", "en1"]);
        assert_eq!(n[1].broadcast_addr(), Ipv4Addr::new(169, 254, 255, 255));
    }

    #[test]
    fn directed_broadcast_without_a_given_one() {
        let n = Nic {
            name: "en9".into(),
            ip: Ipv4Addr::new(10, 1, 2, 3),
            prefix: 16,
            broadcast: None,
            up: true,
            loopback: false,
        };
        assert_eq!(n.broadcast_addr(), Ipv4Addr::new(10, 1, 255, 255));
        assert_eq!(n.label(), "en9 10.1.2.3/16");
    }
}
