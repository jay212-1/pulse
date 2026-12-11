//! Packets from the network can be anything: every parser takes random,
//! cut-off and corrupted packets without panicking.

use pulse_core::model::ConsoleModel;
use pulse_core::{artnet, osc, sacn, snmp};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn seeds() -> Vec<Vec<u8>> {
    let channels: Vec<u8> = (0..=255).collect();
    vec![
        artnet::dmx(1, 7, &channels),
        sacn::data(
            &sacn::Data {
                cid: [3; 16],
                source_name: "desk".into(),
                priority: 100,
                sequence: 9,
                universe: 2,
                terminated: false,
                preview: false,
                start_code: 0,
                channels: 256,
            },
            &channels,
        ),
        osc::encode(
            "/xinfo",
            &[
                osc::Arg::Str("10.0.0.2".into()),
                osc::Arg::Str("X32".into()),
                osc::Arg::Int(4),
                osc::Arg::Float(1.5),
                osc::Arg::Blob(vec![1, 2, 3]),
            ],
        ),
        snmp::Message::get("public", 42, vec![snmp::sys_name(), snmp::if_descr(3)]).encode(),
        b"WING,10.0.0.3,PGM,ngc-full,S123,2.1".to_vec(),
    ]
}

fn parse_all(b: &[u8]) {
    let _ = artnet::parse(b);
    let _ = sacn::parse(b);
    let _ = osc::decode(b);
    let _ = snmp::Message::decode(b);
    for m in ConsoleModel::ALL {
        let _ = pulse_net::console::parse(m, b);
    }
    let _ = pulse_net::icmp::is_reply(b, 1, b"pulse");
}

#[test]
fn every_parser_survives_cut_and_corrupted_packets() {
    let seeds = seeds();
    for s in &seeds {
        parse_all(s);
        for len in 0..=s.len() {
            parse_all(&s[..len]);
        }
    }
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for _ in 0..200_000 {
        let mut b = seeds[rng.below(seeds.len())].clone();
        for _ in 0..1 + rng.below(6) {
            let i = rng.below(b.len());
            match rng.below(4) {
                0 => b[i] = rng.next() as u8,
                1 => b[i] = [0x00, 0x7f, 0x80, 0xff][rng.below(4)],
                2 => b.truncate(i),
                _ => b.insert(i, rng.next() as u8),
            }
            if b.is_empty() {
                break;
            }
        }
        parse_all(&b);
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..100_000 {
        let n = rng.below(600);
        let b: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        parse_all(&b);
    }
}
