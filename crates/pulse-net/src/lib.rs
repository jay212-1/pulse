//! # pulse-net
//!
//! The network side of Pulse. It only asks: the probes ([`probe::Probe`]: ping
//! without administrator rights, TCP port, console queries, Art-Net, mDNS,
//! NDI, interfaces), the listeners (Art-Net, mDNS), discovery, and the
//! [`monitor::Monitor`]
//! that schedules them gently (spread out, under a packet limit, every run
//! isolated with a hard timeout) and feeds the status engine of `pulse-core`.
//!
//! Two things change a device, each only when the user clicked it: waking a
//! computer ([`wake`], through [`Monitor::act`]), and what NDI Screen shows
//! ([`player::send`]).

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod agent;
pub mod artnet;
pub mod console;
mod control;
pub mod discovery;
pub mod found;
pub mod http;
pub mod icmp;
#[cfg(windows)]
mod icmp_windows;
pub mod interfaces;
pub mod mdns;
pub mod monitor;
pub mod neighbours;
pub mod pjlink;
pub mod player;
pub mod probe;
pub mod recorder;
pub mod sacn;
pub mod show_master;
pub mod snmp;
pub mod status_page;
pub mod timecode;
pub mod tools;
pub mod udp;
pub mod wake;

pub use found::Found;
pub use icmp::Method;
pub use interfaces::Nic;
pub use monitor::{Mode, Monitor, Options, Shared};
