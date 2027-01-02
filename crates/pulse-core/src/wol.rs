//! Wake-on-LAN: MAC addresses however they are written, the magic packet,
//! and reading this computer's table of neighbours (ARP) for a device's MAC.

use std::fmt;
use std::net::Ipv4Addr;

/// The "discard" port, where magic packets usually go. The sleeping network
/// card looks at the content only.
pub const PORT: u16 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mac(pub [u8; 6]);

impl Mac {
    /// "AA:BB:CC:DD:EE:FF", "aa-bb-…", "aabb.ccdd.eeff", "aabbccddeeff", and
    /// "0:1b:2:…" as macOS writes it. Nothing that is no single device's
    /// address (zero, broadcast, multicast).
    pub fn parse(s: &str) -> Option<Mac> {
        let s = s.trim();
        let hex: String = if s.contains([':', '-']) {
            let parts: Vec<&str> = s.split([':', '-']).collect();
            if parts.len() != 6 || parts.iter().any(|p| p.is_empty() || p.len() > 2) {
                return None;
            }
            parts.iter().map(|p| format!("{p:0>2}")).collect()
        } else {
            s.split('.').collect()
        };
        if hex.len() != 12 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut mac = [0u8; 6];
        for (i, b) in mac.iter_mut().enumerate() {
            *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
        }
        (mac != [0; 6] && mac[0] & 1 == 0).then_some(Mac(mac))
    }

    /// Six times FF, then the address sixteen times.
    pub fn magic_packet(self) -> [u8; 102] {
        let mut out = [0xff; 102];
        for chunk in out[6..].chunks_exact_mut(6) {
            chunk.copy_from_slice(&self.0);
        }
        out
    }

    /// Whom a received magic packet wants to wake.
    pub fn of_magic_packet(data: &[u8]) -> Option<Mac> {
        let mac = Mac(data.get(6..12)?.try_into().ok()?);
        (data.len() >= 102 && data[..102] == mac.magic_packet()).then_some(mac)
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{g:02X}")
    }
}

/// The neighbours in the output of `arp -an` (macOS), `arp -a` (Windows) or
/// in `/proc/net/arp` (Linux): each line an IPv4 address and then a MAC.
pub fn neighbours(text: &str) -> Vec<(Ipv4Addr, Mac)> {
    text.lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            let ip = words.find_map(|w| w.trim_matches(['(', ')']).parse().ok())?;
            // Only written with separators: no flags or interface names.
            let mac = words
                .filter(|w| w.contains([':', '-']))
                .find_map(Mac::parse)?;
            Some((ip, mac))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Mac = Mac([0x00, 0x1b, 0x21, 0x0a, 0xbc, 0x05]);

    #[test]
    fn a_mac_address_in_every_usual_spelling() {
        for s in [
            "00:1B:21:0A:BC:05",
            " 00-1b-21-0a-bc-05 ",
            "0:1b:21:a:bc:5",
            "001b.210a.bc05",
            "001B210ABC05",
        ] {
            assert_eq!(Mac::parse(s), Some(M), "{s}");
        }
        assert_eq!(M.to_string(), "00:1B:21:0A:BC:05");
        for s in [
            "",
            "00:1b:21:0a:bc",
            "00:1b:21:0a:bc:05:06",
            "00:1b:21:0a:bc:0g",
            "00:1b:21:0a:bc:005",
            "00::21:0a:bc:05",
            "ü01b210abc05",
            "00:00:00:00:00:00",
            "ff:ff:ff:ff:ff:ff",
            "01:00:5e:00:00:fb",
        ] {
            assert_eq!(Mac::parse(s), None, "{s}");
        }
    }

    #[test]
    fn the_magic_packet_names_its_computer() {
        let p = M.magic_packet();
        assert_eq!(p[..6], [0xff; 6]);
        assert_eq!(p[6..12], M.0);
        assert_eq!(p[96..], M.0);
        assert_eq!(Mac::of_magic_packet(&p), Some(M));
        assert_eq!(Mac::of_magic_packet(&p[..101]), None);
        let mut broken = p;
        broken[50] ^= 1;
        assert_eq!(Mac::of_magic_packet(&broken), None);
    }

    #[test]
    fn the_neighbours_of_every_system() {
        let want = vec![(Ipv4Addr::new(10, 0, 0, 7), M)];
        let mac = "? (10.0.0.7) at 0:1b:21:a:bc:5 on en0 ifscope [ethernet]\n\
                   ? (10.0.0.8) at (incomplete) on en0 ifscope [ethernet]\n\
                   ? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]\n";
        assert_eq!(neighbours(mac), want);
        let linux = "IP address       HW type     Flags       HW address            Mask     Device\n\
                     10.0.0.7         0x1         0x2         00:1b:21:0a:bc:05     *        eth0\n\
                     10.0.0.8         0x1         0x0         00:00:00:00:00:00     *        eth0\n";
        assert_eq!(neighbours(linux), want);
        let windows = "\r\nSchnittstelle: 10.0.0.2 --- 0xb\r\n  Internetadresse  Physische Adresse  Typ\r\n  \
                       10.0.0.7         00-1b-21-0a-bc-05  dynamisch\r\n  \
                       10.0.0.255       ff-ff-ff-ff-ff-ff  statisch\r\n";
        assert_eq!(neighbours(windows), want);
        assert!(neighbours("").is_empty());
    }
}
