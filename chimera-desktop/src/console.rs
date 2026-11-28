// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console on a local socket: the unit's protocol, one client at a
//! time, polled at the top of the sim's frame. An answer never holds it past its `AnswerClock`.

#[cfg(test)]
use chimera_core::console::SHOT_HEADER;
use chimera_core::console::{
    AnswerClock, CardAnswer, Console, Frame, Hands, Out, Served, Stalled, Stats, Unit, answer,
};
use chimera_core::ui::UiState;
use chimera_hal::Ms;

use chimera_desktop::store::DirStore;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub const ADDR: &str = "127.0.0.1:7341";

/// Bytes read per frame at most: a flood without a newline can't hold the frame.
const READ_BUDGET: usize = 1024;

/// A connection and its half-read line: a new client starts a new line.
struct Client {
    stream: TcpStream,
    line: Console,
}

pub struct SocketConsole {
    listener: TcpListener,
    client: Option<Client>,
    /// The clock an answer's deadlines read: the wall's, or a test's.
    clock: fn() -> Ms,
}

/// Milliseconds since the console's first read of it.
fn wall_ms() -> Ms {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    Ms(EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u32)
}

/// A loopback socket address, or why not: the console can `rm`, `put`
/// and `dfu`, so it is never on the LAN.
pub fn loopback(addr: &str) -> Result<SocketAddr, String> {
    let a: SocketAddr = addr.parse().map_err(|e| format!("{addr}: {e}"))?;
    if a.ip().is_loopback() {
        Ok(a)
    } else {
        Err(format!(
            "{addr} is not loopback; the console can rm, put and dfu"
        ))
    }
}

/// The console on `addr` (loopback only), or why not.
pub fn bind(addr: &str) -> Result<SocketConsole, String> {
    SocketConsole::bind(loopback(addr)?).map_err(|e| format!("{addr}: {e}"))
}

/// The console on `addr`, or off, and why said.
pub fn bind_or_off(addr: &str) -> Option<SocketConsole> {
    bind(addr)
        .inspect_err(|e| eprintln!("console off: {e}"))
        .ok()
}

impl SocketConsole {
    pub fn bind(addr: impl ToSocketAddrs) -> std::io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(SocketConsole {
            listener,
            client: None,
            clock: wall_ms,
        })
    }

    /// Take the newest waiting client: it replaces the old one. Whether one came.
    fn accept(&mut self) -> bool {
        let mut came = false;
        while let Ok((stream, _)) = self.listener.accept() {
            // No Nagle: an answer is several small writes, and each would
            // wait out the client's delayed ACK (40 ms a request).
            let _ = stream.set_nodelay(true);
            if stream.set_nonblocking(true).is_ok() {
                self.client = Some(Client {
                    stream,
                    line: Console::new(),
                });
                came = true;
            }
        }
        came
    }

    /// Headless, between laps: back when a client comes, sends or leaves,
    /// else after `max`. Idle, the sim sleeps instead of drawing.
    pub fn wait(&mut self, max: Duration) {
        let end = Instant::now() + max;
        let mut byte = [0u8; 1];
        while Instant::now() < end {
            if self.accept() {
                return;
            }
            if let Some(c) = &self.client {
                match c.stream.peek(&mut byte) {
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    _ => return,
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[cfg(test)]
    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.listener.local_addr().unwrap()
    }

    /// The frame's top: take the newest waiting client (it replaces the
    /// old one), read its bytes into the line, answer at most one request.
    pub fn service(&mut self, unit: &mut impl Unit) -> Served {
        self.accept();
        let Some(c) = self.client.as_mut() else {
            return Served::Idle;
        };
        let mut byte = [0u8; 1];
        for _ in 0..READ_BUDGET {
            match c.stream.read(&mut byte) {
                Ok(1) => {
                    if let Some(req) = c.line.push(byte[0]) {
                        let out = &mut StreamOut::new(&mut c.stream, self.clock);
                        if answer(req, unit, out).is_err() {
                            self.client = None;
                        }
                        return Served::Answered;
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                // EOF or a reset: the client left.
                _ => {
                    self.client = None;
                    break;
                }
            }
        }
        Served::Idle
    }
}

/// The sim as the console sees it: no AUDIO LOAD, no bench.
pub struct DeskUnit<'a> {
    pub ui: &'a UiState,
    pub frame: Frame<'a>,
    /// `key` and `turn`'s queue. `None`: they answer not in this build.
    pub hands: Option<&'a mut Hands>,
    /// `ed set`'s queue. `None`: it answers not in this build.
    pub ed: Option<&'a mut chimera_core::console::EdState>,
    /// The sim's card, for `ls` and `put` (TAPE sources from the editor).
    /// `None`: they answer not in this build.
    pub files: Option<&'a mut DirStore>,
}

impl Unit for DeskUnit<'_> {
    fn ui(&self) -> &UiState {
        self.ui
    }
    fn stats(&mut self) -> Option<Stats> {
        None
    }
    fn bench(&self) -> Option<&str> {
        None
    }
    fn card(&mut self) -> Option<CardAnswer> {
        None
    }
    fn frame(&self) -> Frame<'_> {
        self.frame
    }
    fn dfu(&mut self) -> Option<()> {
        None
    }
    fn boot(&self) -> Option<chimera_core::boot::BootSeen> {
        None
    }
    #[cfg(feature = "midi")]
    fn midi(&self) -> Option<chimera_core::console::MidiStats> {
        use std::sync::atomic::Ordering;
        Some(chimera_core::console::MidiStats {
            faults: crate::midi::FAULTS.load(Ordering::Relaxed),
            drops: crate::midi::DROPS.load(Ordering::Relaxed),
            ctrl_drops: crate::midi::CTRL_DROPS.load(Ordering::Relaxed),
            usb_drops: 0,
        })
    }
    fn usb_regs(&self) -> Option<chimera_core::boot::UsbRegs> {
        None
    }
    fn ed(&mut self) -> (&UiState, Option<&mut chimera_core::console::EdState>) {
        (self.ui, self.ed.as_deref_mut())
    }
    fn hands(&mut self) -> Option<&mut Hands> {
        self.hands.as_deref_mut()
    }
    type Files = DirStore;
    fn files(&mut self) -> Option<&mut Self::Files> {
        self.files.as_deref_mut()
    }
}

/// A non-blocking stream as `Out`, for one answer: `WouldBlock` retries
/// until its `AnswerClock` expires; any other failure means the client left.
struct StreamOut<'a> {
    s: &'a mut TcpStream,
    now: fn() -> Ms,
    clock: AnswerClock,
}

impl<'a> StreamOut<'a> {
    fn new(s: &'a mut TcpStream, now: fn() -> Ms) -> Self {
        StreamOut {
            s,
            now,
            clock: AnswerClock::start(now()),
        }
    }
}

impl Out for StreamOut<'_> {
    fn now(&self) -> Ms {
        (self.now)()
    }

    fn fresh(&mut self) {
        self.clock = AnswerClock::start((self.now)());
    }

    /// `put`'s data: the next byte the client sent, or `None` once
    /// `wait_ms` pass without one (or it left).
    fn recv(&mut self, wait_ms: u32) -> Option<u8> {
        let start = (self.now)();
        let mut byte = [0u8; 1];
        loop {
            match self.s.read(&mut byte) {
                Ok(1) => return Some(byte[0]),
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    if (self.now)().since(start) >= wait_ms {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                _ => return None,
            }
        }
    }

    fn put(&mut self, mut bytes: &[u8]) -> Result<(), Stalled> {
        while !bytes.is_empty() {
            match self.s.write(bytes) {
                Ok(0) => return Err(Stalled),
                Ok(n) => {
                    bytes = &bytes[n..];
                    self.clock.progress((self.now)());
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e)
                    if e.kind() == ErrorKind::WouldBlock && !self.clock.expired((self.now)()) =>
                {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(_) => return Err(Stalled),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimera_core::console::{ANSWER_MS, STALL_MS};
    use chimera_core::ui::theme;
    use chimera_core::ui::theme_settings::{Accent, Palette, ThemeSettings, palette};
    use chimera_hal::FB_SIZE;
    use embedded_graphics_core::pixelcolor::raw::{RawData, RawU16};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    fn client(con: &SocketConsole) -> TcpStream {
        let c = TcpStream::connect(con.local_addr()).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        c
    }

    /// A fresh UI, a framebuffer of known pixels that the theme recolours,
    /// and a palette that isn't the identity.
    fn fb_unit() -> (Box<UiState>, Box<[u16; FB_SIZE]>, Palette) {
        let pal = palette(&ThemeSettings {
            accent: Accent::Amber,
            ..ThemeSettings::DEFAULT
        });
        assert_ne!(pal, Palette::IDENTITY);
        let mut fb: Box<[u16; FB_SIZE]> = vec![0u16; FB_SIZE].try_into().unwrap();
        for (i, px) in fb.iter_mut().enumerate() {
            *px = (i as u16).wrapping_mul(7919);
        }
        for (i, c) in [theme::ACCENT, theme::ACCENT_SOFT, theme::BG]
            .into_iter()
            .enumerate()
        {
            fb[i * 1000] = RawU16::from(c).into_inner();
        }
        (Box::new(UiState::new()), fb, pal)
    }

    fn serve_until_answered(con: &mut SocketConsole, unit: &mut impl Unit) -> bool {
        for _ in 0..100 {
            if con.service(unit) == Served::Answered {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn read_line(c: &mut TcpStream) -> String {
        let mut line = Vec::new();
        let mut b = [0u8; 1];
        while line.last() != Some(&b'\n') {
            c.read_exact(&mut b).unwrap();
            line.push(b[0]);
        }
        String::from_utf8(line).unwrap()
    }

    /// Lines up to and including `OK` or `ERR …`.
    fn read_until_terminal(c: &mut TcpStream) -> String {
        let mut text = String::new();
        loop {
            let line = read_line(c);
            text.push_str(&line);
            if line == "OK\n" || line.starts_with("ERR ") {
                return text;
            }
        }
    }

    fn read_shot(c: &mut TcpStream) -> Vec<u8> {
        assert_eq!(read_line(c), SHOT_HEADER);
        let mut body = vec![0u8; FB_SIZE * 2];
        c.read_exact(&mut body).unwrap();
        assert_eq!(read_line(c), "OK\n");
        body
    }

    fn shot_is(request: &[u8], expect: impl Fn(u16) -> u16) {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut c = client(&con);
        c.write_all(request).unwrap();
        let unit = &mut DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        assert!(serve_until_answered(&mut con, unit));
        let body = read_shot(&mut c);
        for (i, px) in body.chunks(2).enumerate() {
            assert_eq!(
                u16::from_be_bytes([px[0], px[1]]),
                expect(fb[i]),
                "pixel {i}"
            );
        }
    }

    /// `bytes` as base64, padded.
    fn base64(bytes: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for group in bytes.chunks(3) {
            let word = group.iter().enumerate().fold(0u32, |word, (idx, &byte)| {
                word | u32::from(byte) << (16 - 8 * idx)
            });
            for place in 0..4 {
                out.push(if place <= group.len() {
                    char::from(ALPHABET[(word >> (18 - 6 * place) & 63) as usize])
                } else {
                    '='
                });
            }
        }
        out
    }

    /// A TAPE source's file, as `write_source` frames one: 30 000 frames.
    fn source_file() -> (String, Vec<u8>) {
        use chimera_core::dsp::tape_engine::read::Shape;
        use chimera_core::name::SoundName;
        use chimera_core::storage::{
            Card, SourceHead, SourceRef, WholeShape, source_crc, source_file, write_source,
        };
        use chimera_hal::store::{ReadSink, Store};
        use core::ops::ControlFlow;
        struct Bytes(Vec<u8>);
        impl ReadSink for Bytes {
            fn begin(&mut self, _: u32) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
            fn chunk(&mut self, bytes: &[u8]) -> ControlFlow<()> {
                self.0.extend_from_slice(bytes);
                ControlFlow::Continue(())
            }
        }
        let frames = 30_000u32;
        let data: Vec<u8> = (0..3 * frames.div_ceil(2) as usize)
            .map(|idx| (idx as u32).wrapping_mul(29) as u8)
            .collect();
        let head = SourceHead {
            sref: SourceRef {
                crc: source_crc(WholeShape::Plain, 1, &data),
                frames,
                rate: 24_000,
            },
            shape: Shape::Plain,
            count: 1,
            root: 6_900,
            period_q16: 0,
            name: SoundName::new("TAPE").unwrap(),
        };
        let mut card = chimera_hal::testkit::MemStore::new(1);
        let mut out = Bytes(Vec::new());
        let file = source_file(head.sref);
        Card::new()
            .run(&mut card, |store, ready| {
                write_source(store, ready, &head, &data)?;
                store.read(ready.volume(), file, &mut out)?;
                Ok::<(), chimera_core::storage::SaveError>(())
            })
            .and_then(|outcome| outcome.result)
            .unwrap();
        (String::from_utf8_lossy(file.stem()).into_owned(), out.0)
    }

    /// A TAPE source onto the sim's card, as the editor sends one (ADR
    /// 0106): READY, its chunk and `end <crc>`, ACK, then OK once read
    /// back and sealed; the same source again answers OK PRESENT.
    #[test]
    fn put_lands_a_tape_source_on_the_sim_card() {
        let root = crate::qa::tests::unique_root();
        let mut store = DirStore::new(root.clone());
        let (stem, file) = source_file();
        let crc = {
            let mut crc = chimera_core::storage::Crc32::new();
            crc.update(&file);
            crc.finish()
        };
        let request = format!("put /CHIMERA/TAPES/{stem}.SRC {} {crc:08X}\n", file.len());
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        for want in ["OK\n", "OK PRESENT\n"] {
            let mut link = client(&con);
            link.write_all(request.as_bytes()).unwrap();
            let sent = file.clone();
            let talk = std::thread::spawn(move || {
                let first = read_line(&mut link);
                if first != "READY\n" {
                    return first;
                }
                let mut lines: String = sent.chunks(48).map(|line| base64(line) + "\n").collect();
                let mut chunk_crc = chimera_core::storage::Crc32::new();
                chunk_crc.update(&sent);
                lines.push_str(&format!("end {:08x}\n", chunk_crc.finish()));
                link.write_all(lines.as_bytes()).unwrap();
                let ack = read_line(&mut link);
                assert_eq!(ack, format!("ACK {}\n", sent.len()));
                read_line(&mut link)
            });
            let unit = &mut DeskUnit {
                hands: None,
                ed: None,
                files: Some(&mut store),
                ui: &ui,
                frame: Frame {
                    fb: &fb,
                    palette: pal,
                },
            };
            assert!(serve_until_answered(&mut con, unit));
            assert_eq!(talk.join().unwrap(), want);
        }
        let landed = std::fs::read(root.join("CHIMERA/TAPES").join(format!("{stem}.SRC"))).unwrap();
        assert_eq!(landed, file);
    }

    #[test]
    fn status_after_a_key_walk_names_the_place() {
        let mut desk = crate::qa::Desk::launch(crate::qa::tests::unique_root());
        desk.tap(minifb::Key::M); // MENU in the sim's key map; opens SETTINGS on release
        let fb: Box<[u16; FB_SIZE]> = vec![0u16; FB_SIZE].try_into().unwrap();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut c = client(&con);
        c.write_all(b"status\n").unwrap();
        let unit = &mut DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &desk.ui,
            frame: Frame {
                fb: &fb,
                palette: Palette::IDENTITY,
            },
        };
        assert!(serve_until_answered(&mut con, unit));
        let text = read_until_terminal(&mut c);
        assert!(text.contains("\nat SETTINGS\n"), "{text}");
        assert!(text.ends_with("OK\n"));
    }

    #[test]
    fn shot_matches_the_framebuffer_through_the_palette() {
        let pal = fb_unit().2;
        shot_is(b"shot\n", |px| pal.map_raw(px));
    }

    #[test]
    fn shot_raw_matches_the_framebuffer() {
        shot_is(b"shot raw\n", |px| px);
    }

    #[test]
    fn stats_and_bench_are_not_in_this_build() {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut c = client(&con);
        c.write_all(b"stats\nbench\n").unwrap();
        let mut unit = DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        for cmd in ["stats", "bench"] {
            assert!(serve_until_answered(&mut con, &mut unit));
            assert_eq!(
                read_until_terminal(&mut c),
                format!("ERR {cmd} is not in this build\n")
            );
        }
    }

    #[test]
    fn dfu_on_the_sim_is_not_in_this_build() {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut c = client(&con);
        c.write_all(b"dfu\n").unwrap();
        let mut unit = DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        assert!(serve_until_answered(&mut con, &mut unit));
        assert_eq!(
            read_until_terminal(&mut c),
            "ERR dfu is not in this build\n"
        );
    }

    #[test]
    fn two_requests_in_one_write_answer_on_two_frames() {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut c = client(&con);
        c.write_all(b"help\nstatus\n").unwrap();
        let mut unit = DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        assert!(serve_until_answered(&mut con, &mut unit));
        let first = read_until_terminal(&mut c);
        assert!(first.starts_with("chimera console 4\n"), "{first}");
        assert_eq!(
            con.service(&mut unit),
            Served::Answered,
            "the second request waited, and the next frame answers it"
        );
        assert!(read_until_terminal(&mut c).starts_with("firmware "));
    }

    #[test]
    fn a_new_client_replaces_the_old() {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let _old = client(&con);
        let mut new = client(&con);
        new.write_all(b"help\n").unwrap();
        let unit = &mut DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        assert!(serve_until_answered(&mut con, unit));
        assert!(read_until_terminal(&mut new).ends_with("OK\n"));
    }

    /// The stall test's clock: a millisecond a read, however loaded the
    /// machine (private #1120).
    static TICKS: AtomicU32 = AtomicU32::new(0);

    fn tick_ms() -> Ms {
        Ms(TICKS.fetch_add(1, Ordering::Relaxed))
    }

    #[test]
    fn a_client_that_stops_reading_stalls_a_shot_in_250_ms() {
        // The client never reads. Loopback buffers hold some shots; ask for
        // shots until the shell drops the client, then read that answer's
        // time on the shell's clock.
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        con.clock = tick_ms;
        let mut c = client(&con);
        let mut unit = DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        let mut stalled = None;
        for _ in 0..200 {
            c.write_all(b"shot\n").unwrap();
            let t = TICKS.load(Ordering::Relaxed);
            serve_until_answered(&mut con, &mut unit);
            if con.client.is_none() {
                stalled = Some(TICKS.load(Ordering::Relaxed) - t);
                break;
            }
        }
        let took = stalled.expect("a reader that never reads stalls a shot");
        assert!((STALL_MS..ANSWER_MS).contains(&took), "{took} ms");
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert!(
            c.read_to_end(&mut Vec::new()).is_ok(),
            "the shell closed the stalled client"
        );
    }

    #[test]
    fn a_taken_port_leaves_the_console_off() {
        let first = SocketConsole::bind("127.0.0.1:0").unwrap();
        assert!(bind_or_off(&first.local_addr().to_string()).is_none());
    }

    #[test]
    fn only_a_loopback_address_takes_the_console() {
        assert!(loopback("127.0.0.1:7341").is_ok());
        assert!(loopback("[::1]:7341").is_ok());
        // The console can rm, put and dfu: never on the LAN.
        assert!(loopback("0.0.0.0:7341").is_err());
        assert!(loopback("203.0.113.5:7341").is_err());
        assert!(
            loopback("localhost:7341").is_err(),
            "a name is not an address"
        );
        assert!(bind_or_off("0.0.0.0:0").is_none());
    }

    #[test]
    fn a_bind_error_says_what_went_wrong() {
        let first = SocketConsole::bind("127.0.0.1:0").unwrap();
        let err = bind(&first.local_addr().to_string()).err().unwrap();
        assert!(err.contains("in use"), "{err}");
        assert!(bind("nonsense").err().unwrap().contains("nonsense"));
    }

    #[test]
    fn waiting_ends_at_a_request_or_the_timeout() {
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let t = Instant::now();
        con.wait(Duration::from_millis(30));
        assert!(
            t.elapsed() >= Duration::from_millis(30),
            "no client: the whole wait"
        );
        let mut c = client(&con);
        let t = Instant::now();
        con.wait(Duration::from_secs(5));
        assert!(
            t.elapsed() < Duration::from_secs(1),
            "a new client ends the wait"
        );
        con.wait(Duration::from_millis(30));
        c.write_all(b"help\n").unwrap();
        let t = Instant::now();
        con.wait(Duration::from_secs(5));
        assert!(
            t.elapsed() < Duration::from_secs(1),
            "a request ends the wait"
        );
    }

    #[test]
    fn a_client_that_leaves_is_forgotten() {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        drop(client(&con));
        let mut unit = DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        assert!(!serve_until_answered(&mut con, &mut unit));
        let mut c = client(&con);
        c.write_all(b"help\n").unwrap();
        assert!(serve_until_answered(&mut con, &mut unit));
        assert!(read_until_terminal(&mut c).ends_with("OK\n"));
    }

    #[test]
    fn a_flood_without_a_newline_is_read_a_budget_a_frame() {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut c = client(&con);
        c.write_all(&[b'a'; 8 * READ_BUDGET]).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let unit = &mut DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        assert_eq!(con.service(unit), Served::Idle);
        let left = con.client.as_ref().unwrap().stream.peek(&mut [0u8; 1]);
        assert_eq!(left.unwrap(), 1, "the rest waits for later frames");
    }

    #[test]
    fn a_new_client_starts_a_fresh_line() {
        let (ui, fb, pal) = fb_unit();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut old = client(&con);
        let mut unit = DeskUnit {
            hands: None,
            ed: None,
            files: None,
            ui: &ui,
            frame: Frame {
                fb: &fb,
                palette: pal,
            },
        };
        old.write_all(b"hel").unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(con.service(&mut unit), Served::Idle);
        let mut new = client(&con);
        new.write_all(b"help\n").unwrap();
        assert!(serve_until_answered(&mut con, &mut unit));
        let text = read_until_terminal(&mut new);
        assert!(text.starts_with("chimera console 4\n"), "{text}");
    }

    /// The keyboard keys that press and turn what `h` does this frame.
    fn keys_for(h: &chimera_core::console::Hand) -> Vec<minifb::Key> {
        use minifb::Key::*;
        let mut keys: Vec<_> = [
            Key1, Key2, Key3, Key4, Key5, Key6, M, Left, Right, Space, Up, Down,
        ]
        .into_iter()
        .filter(|&k| {
            crate::controls::button_for(k)
                .is_some_and(|b| h.holds(chimera_core::console::Switch::Button(b)))
        })
        .collect();
        for (&d, &k) in h.detents.iter().zip(&crate::controls::ENCODER_KEYS) {
            match d {
                0 => {}
                1 => keys.push(k),
                -1 => keys.extend([LeftShift, k]),
                _ => panic!("one detent a frame at the sim's 33 ms: {d}"),
            }
        }
        keys
    }

    /// `key` and `turn` through the socket move the UI frame by frame as the
    /// same presses and turns on the keyboard do.
    #[test]
    fn key_and_turn_reach_the_ui_as_the_keyboard_does() {
        use crate::qa::Desk;
        let mut by_console = Desk::launch(crate::qa::tests::unique_root());
        let mut by_keys = Desk::launch(crate::qa::tests::unique_root());
        let start = by_console.ui.location();
        let fb: Box<[u16; FB_SIZE]> = vec![0u16; FB_SIZE].try_into().unwrap();
        let mut con = SocketConsole::bind("127.0.0.1:0").unwrap();
        let mut c = client(&con);
        let status = |d: &Desk| {
            let mut s = String::new();
            chimera_core::console::write_status(&d.ui, &mut s).unwrap();
            s
        };
        let mut moved = false;
        for line in [
            "key MENU",
            "key PLUS",
            "key EDIT",
            "turn 3 2",
            "turn 3 -1",
            "key SEQ",
            "key MENU",
            "key MIX+B2 200",
            "turn 1 -3",
            "key MIX",
            "key B1 900",
        ] {
            c.write_all(format!("{line}\n").as_bytes()).unwrap();
            let unit = &mut DeskUnit {
                ui: &by_console.ui,
                frame: Frame {
                    fb: &fb,
                    palette: Palette::IDENTITY,
                },
                hands: Some(&mut by_console.hands),
                ed: None,
                files: None,
            };
            assert!(serve_until_answered(&mut con, unit));
            assert_eq!(read_line(&mut c), "OK\n", "{line}");
            for frame in 0.. {
                let hand = by_console.frame(&[]);
                by_keys.frame(&keys_for(&hand));
                assert_eq!(
                    by_console.ui.location(),
                    by_keys.ui.location(),
                    "{line} {frame}"
                );
                assert_eq!(status(&by_console), status(&by_keys), "{line} {frame}");
                moved |= by_console.ui.location() != start;
                if by_console.hands.idle() {
                    break;
                }
            }
        }
        assert!(moved, "the gestures went somewhere");
    }
}
