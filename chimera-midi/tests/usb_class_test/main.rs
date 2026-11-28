// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The configuration descriptor the unit serves, enumerated through
//! usb-device on a fake bus: the console's CDC (usbd-serial) alone (bank 2
//! closed at boot), with USB MIDI's function (the bench builds'), and with
//! USB audio's stream in that function (every shipping build's, ADR 0256),
//! as `chimera-board`'s `connect` builds the device. Each
//! must reach the host whole: past usb-device's control buffer,
//! GET_DESCRIPTOR fails and the host gives the port up (11b82462 on the
//! unit). The audio layout is parsed to the last byte: IADs, interfaces
//! and alt settings, the class-specific chain, endpoints.

use std::sync::Mutex;

use chimera_midi::uac;
use chimera_midi::uac_link::Alt;
use chimera_midi::uac_out;
use chimera_midi::usb_class::{
    CABLES, CONTROL_BUF, Ids, MARGIN, Stream, cable_count, config_len, descriptors, device,
    jack_name, ms_total, names,
};
use chimera_midi::usb_config::{
    self, Audio as StaticAudio, Eps, Layout as StaticLayout, Owner, Replies,
};
use usb_device::bus::PollResult;
use usb_device::class_prelude::*;
use usb_device::descriptor::descriptor_type;
use usb_device::endpoint::{IsochronousSynchronizationType, IsochronousUsageType};
use usb_device::{Result, UsbDirection};
use usbd_serial::SerialPort;

mod cables;
mod cut_reads;
mod host;
mod parses;
mod statics;

#[derive(Default)]
struct State {
    next_in: usize,
    next_out: usize,
    setup: Option<[u8; 8]>,
    sent: Vec<u8>,
    in_done: bool,
    stalled: bool,
    /// IN packets the host still reads this step; `None` all of them.
    cut: Option<usize>,
    /// A bus reset at the next poll.
    reset: bool,
    /// Endpoints halted, by address.
    halted: Vec<u8>,
}

/// EP0 only: one SETUP in at a time, every IN packet kept.
#[derive(Default)]
struct Fake(Mutex<State>);

impl UsbBus for Fake {
    fn alloc_ep(
        &mut self,
        dir: UsbDirection,
        addr: Option<EndpointAddress>,
        _: EndpointType,
        _: u16,
        _: u8,
    ) -> Result<EndpointAddress> {
        if let Some(a) = addr {
            return Ok(a);
        }
        let s = self.0.get_mut().unwrap();
        let n = match dir {
            UsbDirection::In => &mut s.next_in,
            UsbDirection::Out => &mut s.next_out,
        };
        *n += 1;
        Ok(EndpointAddress::from_parts(*n, dir))
    }
    fn enable(&mut self) {}
    fn reset(&self) {
        self.0.lock().unwrap().halted.clear();
    }
    fn set_device_address(&self, _: u8) {}
    fn write(&self, ep: EndpointAddress, buf: &[u8]) -> Result<usize> {
        let mut s = self.0.lock().unwrap();
        assert_eq!(ep.index(), 0, "only EP0 writes here");
        s.sent.extend_from_slice(buf);
        // A host that stops reading leaves the packet unacknowledged.
        match &mut s.cut {
            Some(0) => {}
            Some(n) => {
                *n -= 1;
                s.in_done = true;
            }
            None => s.in_done = true,
        }
        Ok(buf.len())
    }
    fn read(&self, ep: EndpointAddress, buf: &mut [u8]) -> Result<usize> {
        let mut s = self.0.lock().unwrap();
        match (ep.index(), s.setup.take()) {
            (0, Some(p)) => {
                buf[..8].copy_from_slice(&p);
                Ok(8)
            }
            _ => Err(UsbError::WouldBlock),
        }
    }
    fn set_stalled(&self, ep: EndpointAddress, stalled: bool) {
        let mut s = self.0.lock().unwrap();
        let a = u8::from(ep);
        s.halted.retain(|&h| h != a);
        if stalled {
            s.stalled = true;
            s.halted.push(a);
        }
    }
    fn is_stalled(&self, ep: EndpointAddress) -> bool {
        self.0.lock().unwrap().halted.contains(&u8::from(ep))
    }
    fn suspend(&self) {}
    fn resume(&self) {}
    fn poll(&self) -> PollResult {
        let mut s = self.0.lock().unwrap();
        if std::mem::take(&mut s.reset) {
            PollResult::Reset
        } else if s.setup.is_some() {
            PollResult::Data {
                ep_out: 1,
                ep_in_complete: 0,
                ep_setup: 1,
            }
        } else if std::mem::take(&mut s.in_done) {
            PollResult::Data {
                ep_out: 0,
                ep_in_complete: 1,
                ep_setup: 0,
            }
        } else {
            PollResult::None
        }
    }
}

/// What the device is built with: the console alone (bank 2 closed), MIDI
/// without the stream (the bench builds, a cable a Part), MIDI and the
/// stream (`default`, `orbit`, `bank2-gate`: one cable).
#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Console,
    Midi,
    Audio,
}

/// The board's class: MIDI, and audio's stream if on, its alt setting as
/// the board's shims keep it (`Alt`).
struct Midi<'a> {
    ids: Ids,
    out: EndpointOut<'a, Fake>,
    inp: EndpointIn<'a, Fake>,
    audio: Option<(EndpointIn<'a, Fake>, Alt)>,
}

impl UsbClass<Fake> for Midi<'_> {
    fn get_configuration_descriptors(&self, w: &mut DescriptorWriter) -> Result<()> {
        let stream = self.audio.as_ref().map(|(ep, alt)| Stream {
            iface: alt.iface(),
            ep,
        });
        descriptors(w, self.ids, &self.out, &self.inp, stream)
    }

    fn get_string(&self, index: StringIndex, _: LangID) -> Option<&str> {
        jack_name(self.ids, index)
    }

    fn get_alt_setting(&mut self, iface: InterfaceNumber) -> Option<u8> {
        self.audio.as_ref()?.1.get(iface)
    }

    fn set_alt_setting(&mut self, iface: InterfaceNumber, alt: u8) -> bool {
        self.audio.as_mut().is_some_and(|(_, a)| a.set(iface, alt))
    }

    fn reset(&mut self) {
        if let Some((_, a)) = &mut self.audio {
            a.reset();
        }
    }
}

/// One answer: the bytes the device sent and whether it stalled.
struct Answer {
    sent: Vec<u8>,
    stalled: bool,
}

/// Each SETUP in turn on one device built as `layout`, as the board's
/// `door::alloc` allocates it: the console, then AudioControl, audio's
/// streaming interface, MIDIStreaming, the jacks' string, MIDI's bulk
/// endpoints and audio's isochronous IN.
fn session(layout: Layout, setups: &[[u8; 8]]) -> Vec<Answer> {
    let alloc = UsbBusAllocator::new(Fake::default());
    let mut serial = SerialPort::new(&alloc);
    let mut class = (layout != Layout::Console).then(|| {
        let ac = alloc.interface();
        let stream = (layout == Layout::Audio).then(|| alloc.interface());
        let ms = alloc.interface();
        let n = cable_count(layout == Layout::Audio);
        let name = names(&alloc, n);
        let out = alloc.bulk(64);
        let inp = alloc.bulk(64);
        let audio = stream.map(|s| {
            let ep = alloc.isochronous(
                IsochronousSynchronizationType::Asynchronous,
                IsochronousUsageType::Data,
                uac::PACKET,
                1,
            );
            (ep, Alt::new(s))
        });
        Midi {
            ids: Ids {
                ac,
                ms,
                name,
                cables: n,
            },
            out,
            inp,
            audio,
        }
    });
    // `connect`'s device, the serial a 96-bit UID in hex.
    let release = match layout {
        Layout::Console => None,
        Layout::Midi => Some(0x0021),
        Layout::Audio => Some(0x0030),
    };
    let mut dev = device(
        &alloc,
        (0x0483, 0x5740),
        "0123456789ABCDEF01234567",
        release,
    );
    setups
        .iter()
        .map(|&setup| {
            {
                let mut s = dev.bus().0.lock().unwrap();
                s.sent.clear();
                s.stalled = false;
                s.setup = Some(setup);
            }
            for _ in 0..200 {
                match class.as_mut() {
                    Some(m) => dev.poll(&mut [&mut serial, m]),
                    None => dev.poll(&mut [&mut serial]),
                };
            }
            let s = dev.bus().0.lock().unwrap();
            Answer {
                sent: s.sent.clone(),
                stalled: s.stalled,
            }
        })
        .collect()
}

/// A descriptor type the tests ask for, as usb-device numbers it.
#[derive(Clone, Copy, Debug)]
#[repr(u8)]
enum DescriptorKind {
    Device = descriptor_type::DEVICE,
    Configuration = descriptor_type::CONFIGURATION,
    String = descriptor_type::STRING,
    Bos = descriptor_type::BOS,
}

/// An interface, numbered as `usb_config::Layout` lays them out: the
/// console's first, then the Audio function's.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Iface {
    Console = 0,
    AudioControl = 2,
    Capture = 3,
    MidiStreaming = 4,
    Playback = 5,
}

fn get_descriptor(kind: DescriptorKind, index: u8) -> [u8; 8] {
    [0x80, 6, index, kind as u8, 0x09, 0x04, 0xFF, 0x03]
}

fn set_interface(iface: Iface, alt: u8) -> [u8; 8] {
    [0x01, 11, alt, 0, iface as u8, 0, 0, 0]
}

fn get_interface(iface: Iface) -> [u8; 8] {
    [0x81, 10, 0, 0, iface as u8, 0, 1, 0]
}

/// What a GET_DESCRIPTOR of `kind` and `index` brings back, and whether
/// the device stalled it.
fn ask(layout: Layout, kind: DescriptorKind, index: u8) -> (Vec<u8>, bool) {
    let a = session(layout, &[get_descriptor(kind, index)]).remove(0);
    (a.sent, a.stalled)
}

/// The configuration whole, its wTotalLength the bytes sent, inside the
/// control buffer, and its descriptors chained to the end.
fn configuration(layout: Layout, interfaces: u8) -> Vec<u8> {
    let (c, stalled) = ask(layout, DescriptorKind::Configuration, 0);
    assert!(!stalled, "GET_DESCRIPTOR(configuration) stalled");
    assert!(c.len() >= 9, "no configuration: {} B", c.len());
    assert_eq!(usize::from(u16::from_le_bytes([c[2], c[3]])), c.len());
    assert!(
        c.len() <= CONTROL_BUF,
        "{} B past the control buffer",
        c.len()
    );
    assert_eq!(c[4], interfaces);
    let mut at = 0;
    while at < c.len() {
        assert!(c[at] >= 2, "a zero-length descriptor at {at}");
        at += usize::from(c[at]);
    }
    assert_eq!(at, c.len());
    c
}

/// The descriptors of a configuration, each its own bytes.
fn chain(c: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    let mut at = 0;
    while at < c.len() {
        let n = usize::from(c[at]);
        v.push(&c[at..at + n]);
        at += n;
    }
    v
}

fn le16(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

// The configuration as one static (private #885): layouts past the control
// buffer, answered by the class from `usb_config`'s bytes.

/// The fake allocator's addresses, in `session`'s order: the console's
/// notification IN 1, data OUT 1, data IN 2; MIDI's OUT 2 and IN 3; the
/// capture's IN 4, the playback's OUT 3 and its feedback IN 5.
const EPS: Eps = Eps {
    cdc: [0x81, 0x82, 0x01],
    midi_out: 0x02,
    midi_in: 0x83,
};

/// The jacks' first string: the device's three, then usb-device's next.
const NAME: u8 = 4;

fn bytes(l: &StaticLayout) -> Vec<u8> {
    let mut b = vec![0u8; usb_config::BUF];
    let n = usb_config::write(&mut b, l).expect("fits the static");
    assert_eq!(n, usb_config::len(l));
    b.truncate(n);
    b
}

/// The shipping layout with the host's playback (ADR 0260): one cable,
/// the stereo capture, the playback's OUT 3 and feedback IN 5.
const DUPLEX: StaticLayout = usb_config::duplex(NAME, 0x02, 0x83, 0x84, (0x03, 0x85));

/// Both streams, the six-channel capture and one cable (private #885).
const FULL: StaticLayout = StaticLayout {
    cables: 1,
    name: NAME,
    eps: EPS,
    audio: Some(StaticAudio {
        capture: 0x84,
        six: true,
        playback: Some((0x03, 0x85)),
    }),
};

/// A class answering GET_DESCRIPTOR(configuration) from its static, and
/// the two streams' alt settings, as the board's: the capture's and the
/// playback's `Alt`, 0 or 1 each.
struct Whole {
    replies: Replies,
    owner: Owner,
    alts: [Alt; 2],
}

impl Whole {
    /// The board's replies: the configuration `bytes`, the device's
    /// descriptor, and strings 0 to 4 with `SERIAL` the serial number.
    fn new(config: &'static [u8], alts: [Alt; 2]) -> Whole {
        let serial = Vec::leak(vec![0u8; 2 + 2 * SERIAL.len()]);
        usb_config::string(SERIAL, serial).unwrap();
        let device = Vec::leak(usb_config::device_descriptor(0x0483, 0x5740, 0x0040).to_vec());
        Whole {
            replies: Replies {
                config,
                device,
                strings: [
                    &usb_config::LANGS,
                    &usb_config::CHIMERA,
                    &usb_config::CHIMERA,
                    serial,
                    &usb_config::CHIMERA,
                ],
            },
            owner: Owner::new(),
            alts,
        }
    }
}

impl UsbClass<Fake> for Whole {
    fn control_in(&mut self, xfer: ControlIn<Fake>) {
        let alts = self.alts;
        self.owner.control_in(xfer, &self.replies, |i| {
            alts.iter()
                .find(|a| u8::from(a.iface()) == i)
                .and_then(|a| a.get(a.iface()))
                .unwrap_or(0)
        });
    }

    fn control_out(&mut self, xfer: ControlOut<Fake>) {
        self.owner.control_out(xfer.request());
    }

    /// The one cable's jack, as the board's `jack_name`.
    fn get_string(&self, index: StringIndex, _: LangID) -> Option<&str> {
        (u8::from(index) == NAME).then_some("Chimera")
    }

    fn get_alt_setting(&mut self, iface: InterfaceNumber) -> Option<u8> {
        self.alts.iter().find_map(|a| a.get(iface))
    }

    fn set_alt_setting(&mut self, iface: InterfaceNumber, alt: u8) -> bool {
        self.alts.iter_mut().any(|a| a.set(iface, alt))
    }

    fn reset(&mut self) {
        self.alts.iter_mut().for_each(Alt::reset);
        self.owner.reset();
    }
}

/// Each SETUP in turn on a device whose class serves `bytes`, the
/// interfaces allocated as the board allocates them: the console, then
/// AudioControl 2, the capture 3, MIDIStreaming 4, the playback 5.
fn static_session(bytes: Vec<u8>, setups: &[[u8; 8]]) -> Vec<Answer> {
    let steps: Vec<Step> = setups.iter().map(|&s| Step::Setup(s)).collect();
    static_steps(bytes, &steps)
}

/// What the host does next: a SETUP read whole, a SETUP whose data stage
/// it stops reading after `n` packets (a timeout, a cancel), or a bus
/// reset.
#[derive(Clone, Copy)]
enum Step {
    Setup([u8; 8]),
    Cut([u8; 8], usize),
    Reset,
}

fn static_steps(bytes: Vec<u8>, steps: &[Step]) -> Vec<Answer> {
    let alloc = UsbBusAllocator::new(Fake::default());
    let mut serial = SerialPort::new(&alloc);
    let _ac = alloc.interface();
    let capture = alloc.interface();
    let _ms = alloc.interface();
    let playback = alloc.interface();
    let mut class = Whole::new(Vec::leak(bytes), [Alt::new(capture), Alt::new(playback)]);
    let mut dev = device(&alloc, (0x0483, 0x5740), SERIAL, Some(0x0040));
    steps
        .iter()
        .map(|&step| {
            {
                let mut s = dev.bus().0.lock().unwrap();
                s.sent.clear();
                s.stalled = false;
                s.in_done = false;
                match step {
                    Step::Setup(p) => (s.setup, s.cut) = (Some(p), None),
                    Step::Cut(p, n) => (s.setup, s.cut) = (Some(p), Some(n)),
                    Step::Reset => s.reset = true,
                }
            }
            for _ in 0..200 {
                dev.poll(&mut [&mut serial, &mut class]);
            }
            let s = dev.bus().0.lock().unwrap();
            Answer {
                sent: s.sent.clone(),
                stalled: s.stalled,
            }
        })
        .collect()
}

/// The serial number the static sessions' device carries.
const SERIAL: &str = "0123";

fn get_status(recipient: u8, index: u8) -> [u8; 8] {
    [0x80 | recipient, 0, 0, 0, index, 0, 2, 0]
}

const GET_CONFIGURATION: [u8; 8] = [0x80, 8, 0, 0, 0, 0, 1, 0];

fn get_config(len: u16) -> [u8; 8] {
    let [lo, hi] = len.to_le_bytes();
    [
        0x80,
        6,
        0,
        DescriptorKind::Configuration as u8,
        0,
        0,
        lo,
        hi,
    ]
}
