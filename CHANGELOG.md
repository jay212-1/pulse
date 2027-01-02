# Changelog

## 1.11.1

- Windows: the installer does not open Pulse afterwards when Showtime Suite asks it not to (`/START=0`).

## 1.11.0

- **Switch projectors over PJLink:** power on, power off, picture off and on (AV mute), and the input, if the
  projector lists its inputs. In the card "Projector" of the device's details (Check and Diagnose), behind the button
  at an area's title, and for the ticked devices in the inventory.
- Switching off is asked about every time, with the names of the projectors.
- While a projector warms up or cools down, Pulse says so and sends nothing. A command goes out once; if the
  projector refuses it, the reason is shown and nothing is repeated.
- **Off on purpose is no problem:** a projector switched off with Pulse is grey ("off on purpose") and does
  not colour the light, also with "must be on" and when its standby leaves the network. That ends when it is switched
  on again, with Pulse or with the remote control. Faults it reports (lamp, temperature ...) still count.
- Only on a click, not in Show mode; every command and how it ended is in the event log and the show history.
- The demo has a projector that can be switched, with its warm-up and cool-down.

## 1.10.0

- **Wake computers over the network (Wake-on-LAN).** A device can have a MAC address, typed in or taken over from
  what the network shows once the device has answered ("Use this MAC"). "Wake" is in the device's details (Check and
  Diagnose), behind the button at an area's title, for the ticked devices in the inventory, and as "Wake all" on the
  monitor page; for several devices only those that do not answer are woken.
- The magic packet goes out on every network of this computer (or the device's own interface), three times. The
  details and the tile show "waking…" until the device answers, or say after 3 minutes what to look at.
- Pulse does this only on a click, never by itself, and not in Show mode. Who was woken and how it ended is in the
  event log and the show history.
- The MAC address is in the pre-show report (HTML, and the last column of the CSV). A duplicated device starts
  without one.
- The demo has a computer that sleeps, to try it.

## 1.9.1

- **Linux:** the program and the agent run on Ubuntu 22.04 and newer (and other distributions from glibc 2.31 on), not only on the newest
  ones like Arch.
- On desktops that leave the window frame to the program (Ubuntu's GNOME under Wayland) the window has a proper
  title bar with its name and the usual buttons.

## 1.9.0

- A device that goes down reports again although its warning was acknowledged: what was acknowledged is the
  warning, not everything after it.
- Networks without a DHCP server (169.254.x.x, e.g. Dante devices on a switch of their own) are searched too:
  Discovery, Art-Net, sACN, consoles, and in the choice of interfaces.
- The ping sweep covers all networks of this computer in one go, or one of them.
- Devices entered with a host name are checked at the address they had last when the name server does not
  answer, instead of turning red.
- Art-Net and sACN: a sender with less than a frame every two seconds gives a warning. It used to jump between
  OK and a warning, because every frame looked like the start of a new sender.

## 1.8.0

New look

- Buttons carry a block with a drawn symbol in Pulse's teal on the left and the word beside it. Tiles, lights,
  areas and the navigation are built the same way: a block with the status symbol, filled for an open problem,
  pale when all is well or acknowledged. Teal means selected or active, never a status.
- Monitor, Show mode and the light window show a larger, filled light. Long names and causes are cut with "…"
  instead of running into each other; Show mode scrolls when many devices have a problem.
- The inventory has its buttons in two rows: adding devices, and what to do with the ticked ones. Pages without
  content say what to do. What goes wrong is said in a banner on top of the window.
- "Add check" sits beside the title of the checks. In a small window the details of a device leave the lights
  more room, and the editor breaks its rows instead of cutting them.
- The status page has the same look and works better on phones.

Fixed: profiles

- Closing a profile whose changes cannot be saved (stick pulled out, folder gone) lost the changes. It now stays
  open and says why; only closing again discards them. A failed save is tried again every few seconds, no longer
  every frame.
- A damaged file dropped on the window closed the open profile. Opening another profile within a second of an
  edit lost the edit.
- "New profile…" in the File menu had no folder to save to. Profiles saved with a byte order mark open.

Fixed: checks and the light

- With many devices the packet limit always served the same ones first; the last ones were hardly checked. Now
  the one that waits longest is next.
- A check whose address or port was changed while it ran could show the old place's answer, and the failures
  counted there. After a run of "unknown" results, old failures no longer count.
- After the computer's clock was set back, checks, graphs, frame rates and timecode stood still until the old
  time came again.
- Switches: a restart was shown for one query only; it now stays yellow for a minute, and the counter's own wrap
  after 497 days is no restart. A switch that says nothing about PoE still tells its ports. Port lists take
  "1 - 4", "1–4" and "4-1". Odd PoE and error counters no longer overflow.
- Projectors: one that keeps the connection half open can no longer hold a check up; faults are shown even when
  the power state is unknown.
- Main and backup computer: without a fingerprint of the show from both, Pulse says "cannot compare" instead of
  "same show". Timecode over midnight is no jump.
- Import from Blueprint matches models by whole words, and two devices of the same name both arrive.
- A ping sweep that was stopped no longer counts into the next one.
- A recording never overwrites another one of the same name.

Fixed: window and status page

- The pre-show check only finished while its page was open.
- "Every device answers as expected." was also said when problems were acknowledged or devices not checked.
- A note typed for one device was offered for the next one in Show mode. Diagnose stayed empty when the selected
  device had been deleted.
- Diagnose named a network twice when cable and Wi-Fi are both in it.
- The status page kept the last colour when Pulse no longer answered; the light turns grey now and the page says
  how old it is. A connection that never answers no longer stops the page.
- The status page's server closes clients that read nothing, and accepts requests that arrive in pieces.

## 1.7.0

- Projectors over PJLink (Epson and most other makes with a network port): on, standby, warming up or cooling
  down, faults (fan, lamp, temperature, cover, filter), lamp hours, input and a muted picture. New check
  "PJLink projector", device kind "Projector" and preset "Projector (Epson and others, PJLink)". With "must be
  on" standby is a failure. Pulse only asks; it never switches a projector.
- PJLink passwords are supported. They are saved in the profile as plain text, like SNMP communities.

## 1.6.0

- Devices can be "behind" a switch or access point (inventory, also for several devices at once). When the
  switch is down, Pulse raises one alarm there ("not reachable, 8 devices behind it") instead of one per
  device. The light is as red as before, the tiles and the event log still show each device. Switches can be
  behind switches. An acknowledged switch hides nothing.
- New check "Switch ports" for managed switches (SNMP, read-only), part of the preset "Managed switch (SNMP)":
  all ports with load, speed and errors, and power over Ethernet. Yellow when a port is over 80 % load, gets
  new errors, has a PoE fault, or the PoE budget is almost used up. Ports that must have 1 Gbit/s can be
  listed: red when down, yellow at 100 Mbit/s. Others at 100 Mbit/s are only mentioned.
- Graphs for the busiest port and the PoE power.

## 1.5.0

- Show Master's state (needs Show Master 1.8.0): missing audio files, no audio device, audio dropouts,
  pre-flight errors, cues with an error, the main/backup link. New check "Show Master", now part of the
  preset "Show Master computer".
- Main and backup computer compared: the new preset "Show Master backup computer" (or "backup of" in the
  check) asks both and says when the backup has another show, another version, is not linked, or lacks files.
- Pulse Agent also passes on what Lantern, Maestro and Beamweave (1.2.0 each) say about themselves: the open
  show, whether it is live, and what does not work, such as a missing file.

## 1.4.0

- Show history: Pulse records every show of a saved profile (status changes, events, and all measurements as
  10 s summaries) next to the profile in `Recordings`. The new page shows a recording as a timeline with the
  light, a row per device and how long it was down, graphs of the selected device and the events. Scroll to
  zoom, drag to move, export the events as CSV. The running show can be looked at, too.
- Recordings are written as they happen, on a thread of their own; a crash loses only the last seconds. Shows
  under a minute leave no file, and the newest 100 are kept.

## 1.3.0

- Timecode check: Pulse listens to MTC (it joins the RTP-MIDI session of the sender) or to LTC on an audio
  input and checks the frame rate, the speed and dropouts. Jumps (a loop in the show) are told from
  dropouts and only mentioned. Optional: stopped timecode is a failure ("must run"). Two new presets.
- The event log also gets what a check notices without a status change: every timecode dropout and jump,
  with its position.
- Status page: each problem says what it does to the light (`light`), for Show Master's new notice.

## 1.2.1

- Status page in the browser on the suite's design tokens: the suite's green, yellow and red, the
  same surfaces and text greys, headings written normally ("Problems", "Areas", "All devices"),
  no rounded pills. The status word in the light stays in capitals.
- `ui_kit.rs` updated to the shared copy (one equivalent line, for older Rust versions in Lantern).

## 1.2.0

- Calmer window on the Showtime Suite's shared design tokens (`ui_kit.rs`, the same file in every suite
  app): one set of surfaces, text greys and status colours with WCAG AA contrast, 4/8 px spacing, five
  text sizes, small radii, one flat shadow. Nothing under 12 px any more.
- No spaced capitals: modes are `Check`, `Show`, `Diagnose`; sidebar groups, area headings and the
  monitor's light ("Warning") are written normally. Device tags read `Critical`, `Optional`,
  `Acknowledged` instead of CRIT/OPT/ACK. The show views keep their large capital light word.
- Device tiles: thinner status edge, smaller radius, the selection blue of the suite.
- Inventory fits narrow windows: the checks column takes the space that is left and ends in "…";
  below about 620 px kind and area, below 470 px also criticality and on/off are left to the editor.
  No sideways scrolling any more.
- The window opens where it was closed, at its last size (not on a monitor that is gone).
- With the keyboard (Tab) the focused control gets a visible ring; animations follow the system's
  "reduce motion".
- New UI test: every page at the minimum size, 1280×720, 1920×1080 and 2560×1440, each at 100, 150 and
  200 % scaling – nothing cut off at the sides, no texts on each other.

## 1.1.0

- NDI Screen: new preset `NDI Screen (NDI on a display)` and device kind `NDI player` for computers
  that run NDI Screen, a tiny player without a UI that shows one NDI source full screen (its own
  repository, `jay212-1/ndi-screen`). The new check `NDI player` asks it on TCP 7472 and turns red
  when the display is black: no source, no signal, source not found, display not connected, NDI
  runtime missing; yellow for the test pattern, output switched off or fewer frames than the source
  sends.
- The detail panel of such a device has an `NDI SCREEN` card: what is on the display, and the
  source (from the NDI sources the player sees), the display, the fit (fit, fill, stretch), output
  on/off and the test pattern. A choice is sent at once (`POST /set`) and the check runs again.
  This is the one place where Pulse changes a device, and only on a click.
- Diagnosis hints for a player that does not answer or does not see its source.

## 1.0.1

- Robustness test: the Art-Net, sACN, OSC, SNMP, console and ICMP parsers take 300,000 random, cut-off and corrupted packets without a crash.

## 1.0.0

- First stable release: the development phase is complete. From here on there are fixes and smaller
  improvements.

## 0.7.0

- Packaging (phase 8): Windows installer (`Pulse-Setup-<v>.exe`, Inno Setup, no admin rights, into
  `Showtime Suite\Pulse`), Linux archive (`pulse-<v>-linux-x86_64.tar.gz`, with menu entry and
  icon), `install.sh` for Linux from the source, and `packaging/build-on-linux.sh`, which builds
  Linux and Windows on one Linux PC.
- Pulse Agent as a download: `pulse-agent-<v>-macos.zip`, `pulse-agent-<v>-windows-x86_64.zip` and
  `pulse-agent-<v>-x86_64-linux.tar.gz`, each with a readme (start, firewall, start at login).
  `pulse-agent --version`.
- `release.sh` as in the other suite apps: builds what this computer can build and uploads it to
  `jay212-1/pulse-releases`; `status` shows what is online, `dry-run` builds and uploads nothing.
- `.pulse` files open with a double-click: on the Mac through the "open documents" event (as in
  Show Master and Blueprint), on Windows through the installer's file association.
- README in English, user guide in German (`docs/ANLEITUNG.md`): profiles, presets including
  Soundcraft Si and grandMA3, the agent, the modes, the status page, what to do when something is
  red.

## 0.6.0

- Status page (phase 7): Pulse's traffic light for phones and other computers of the crew, read-only,
  on TCP 7470, with problems first, areas and all devices; it updates every 2 seconds and says when
  the connection to Pulse is lost. Off by default; "Status page" in the status bar switches it on
  and shows its address. While on, it is announced as `_pulse._tcp`.
- Pulse Agent: a small program for show computers (`pulse-agent`, TCP 7471). Asked by Pulse, it
  tells CPU, memory, free disk space and whether named programs run (e.g. Show Master, Lantern,
  QLab). It only answers; it sends nothing by itself and changes nothing. New check "Pulse Agent"
  and preset "Show computer with Pulse Agent".
- sACN (E1.31): new check "sACN universe": frames per second and who sends at which priority. A
  backup at a lower priority is fine, two sources at the same priority are a conflict. Pulse joins
  the universe's multicast group only while a check needs it. Preset "Lighting desk (sACN)".
- SNMP: new check "SNMP switch" (v2c, read-only): the switch answers, and a chosen port is up and
  gets no new errors; a restart shows. Preset "Managed switch (SNMP)".
- Import from Blueprint: "Import from Blueprint…" in the inventory takes over the devices of a
  Showtime exchange file (Blueprint 0.2.4 and later) with a preset from their kind and model, the
  location as the area and their address. Devices without an address come in switched off;
  devices already there only get what they lack.
- Presets for the Soundcraft Si Impact / Expression / Performer (ping and the HiQnet control port
  TCP 3804) and grandMA3 (ping, ArtPoll and the universe's frames).
- Frame rates are right from the first frame: no false "only 2 frames per second" when a universe
  starts or Pulse has just started.
- The demo has a media server sending sACN, the core switch over SNMP and Pulse Agent on the backup
  computer; now and then Lantern stops there.
- Simulator: sACN sender, SNMP switch and Pulse Agent.

## 0.5.0

- Simulator (phase 6): `pulse-sim`, invented show devices on this computer. A desk that answers
  its X32/M32, X Air or Wing query, an Art-Net node that answers ArtPoll, a lighting desk sending
  a universe, TCP services, Dante, Lantern and NDI announcements. Each device can be switched
  off, its port closed, its answers slowed or its frame rate lowered. It never announces
  anything on the real network.
- The demo profile now runs on the simulator. All its devices really answer, and now and then a
  stagebox, the light desk or Show Master has a problem for a while. The IEM rack and the
  projector still never answer.
- `pulse-sim` as a program: runs the demo devices and writes a profile for them
  (`pulse-sim [PROFILE] [--calm]`).
- Console checks can use another port than the model's standard one.
- Integration tests against the simulator. Every kind of check passes, faults turn the right
  devices yellow or red with the right cause, and they recover. A scenario runs, and 100 devices
  stay within the packet limit.
- Network load measured with 100 devices: 2.9 kB/s sent, 51 packets/s, 2 % CPU. See
  `docs/netzlast.md`.
- The load counters count a run postponed by the packet limit once, and record how late it
  started.
- Discovery: a known device counts as seen when anything answers at its address or host name.

## 0.4.0

- Modes (phase 5): CHECK, SHOW and DIAGNOSE in the top bar.
- Pre-show check: every check runs at once and more thoroughly (five echo requests per ping),
  a checklist with progress, problems first; known problems can be acknowledged on the spot.
  "Technology released" with name and time writes a report: a self-contained HTML page (prints
  well) and a CSV, next to the profile in "Reports".
- Show mode: a calm view with the light large, only devices with a problem as big tiles (the
  unacknowledged ones blink slowly), every area as one quiet line, no dialogs. An alert sound
  when the light gets worse or a device gets a problem, off by default.
- Light window: the traffic light with its reasons in a window of its own, for a second monitor
  (F or F11: fullscreen).
- Diagnosis: one device at a time with graphs of latency, jitter, loss, connect time, answer
  time and frame rate (with their limits, over 5, 15 or 60 minutes), raw data, check now,
  plain-language hints (address outside this computer's networks, firewall blocks ping, Wi-Fi
  or cable losses, Art-Net only visible as broadcast, multicast blocked by IGMP snooping ...),
  a test of one TCP port and traceroute.

## 0.3.0

- Protocol checks (phase 4): console queries (Behringer X32/M32 and X Air via OSC `/xinfo`, Wing
  via its discovery answer; name, model and firmware, nothing is changed on the desk),
  Art-Net nodes (ArtPoll every 3 s, only while needed, answered by ArtPollReply), Art-Net
  universes (frames per second, last frame, who sends, a warning when two senders collide or
  the frame rate drops), mDNS services (Dante, Lantern or any type), NDI sources (announced via
  `_ndi._tcp` and their port open; no NDI SDK needed), and network interfaces of this computer.
- Devices can name the interface to check from; if it is down, their checks say so (unknown,
  not red) instead of blaming the device.
- Presets: X32/M32, X Air, Wing, other consoles (basic checks), Dante device, NDI source,
  Art-Net node, lighting desk, tablet on Wi-Fi, Show Master, Lantern, switch, access point.
- Auto discovery: a new page lists what announces itself or answers (mDNS, NDI, Dante,
  Art-Net nodes, consoles) and, after you confirm it, a gentle ping sweep of one subnet
  (20 addresses per second). New devices are added with one click (or all at once) with the
  preset that suits them; devices already in the inventory and expected devices nobody saw are
  listed too. The navigation shows how many new devices were found.
- Inventory: "Add from preset", "Add check" with every kind of check and their settings, an
  interface chooser.

## 0.2.0

- The window (phase 3), in the suite's look: a start screen with new profile, open, recent
  profiles and a demo venue; Save, Save as / export, profiles saved shortly after each change.
- Monitor page: the overall light with symbol and word, the reasons ("IEM rack: not reachable
  since 15:54:35"), the counts and the acknowledged problems; a tile per device grouped by area
  (or problems first, or by name) with status, address, latency and "seen … ago"; search,
  "problems only", areas in the navigation with their own lights. Colour is never the only sign:
  every status has its own drawn symbol and word.
- Detail panel: status, cause and since when, acknowledge with a note, check now, every check
  with what it proves (check depth), how it was measured, values and raw data, latest events.
- Inventory: all devices in a list, several selected for bulk changes (area, criticality, on/off,
  Wi-Fi or wired thresholds), duplicate, delete with confirmation; a form per device with its
  checks (ping, TCP port; interval, timeout, thresholds, critical) and its debounce.
- Event log: newest first, search, filter by status and area, CSV export.
- Status bar with the ping method, the counts and the network load Pulse causes.
- App icon (a teal pulse), `install-mac.sh` and the DMG build, so Pulse can be installed on a Mac.

## 0.1.0

- The core of Pulse (phase 2): inventory with devices, checks, thresholds and hysteresis per
  device; venue profiles as `.pulse` files (JSON with schema version, saved atomically).
- Status engine: red only after N failures in a row, green only after M passes, flapping turns
  yellow, partial failures are yellow, critical ones red. Area and overall lights by criticality
  (critical red -> red, important red or critical yellow -> yellow, optional at most yellow or
  ignored), always with a reason ("Stagebox SL: not reachable since 00:42"). Acknowledged
  problems stay visible but no longer colour the light and end by themselves once the device is OK.
- Every result says how deep the check looked (reachable, port open, present, answers, data).
- Probes: ping with latency, jitter and loss over a rolling window, without administrator rights
  (ICMP datagram sockets on macOS and Linux, `IcmpSendEcho` on Windows, TCP fallback otherwise,
  the method is shown); TCP port check (connect and close, nothing sent).
- Monitor: every check on its own interval, spread out in time, under a packet limit (50/s by
  default), each run isolated with a hard timeout; down checks back off; network load is counted.
- Event log with filter and CSV export; history of the measurements for the graphs.
