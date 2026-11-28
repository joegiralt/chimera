// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Takes nothing: every put stalls.
struct Wall;
impl Out for Wall {
    fn now(&self) -> chimera_hal::Ms {
        chimera_hal::Ms(0)
    }
    fn put(&mut self, _: &[u8]) -> Result<(), Stalled> {
        Err(Stalled)
    }
}

#[test]
fn a_stall_is_returned_from_every_answer() {
    let mut u = Fake::new();
    u.bench = Some("x\n".into());
    u.stats = Some(Stats {
        audio: audio(),
        loop_avg_us: 1,
        loop_peak_us: 2,
        streams: None,
        usb: None,
        panel: None,
    });
    let mut c = Console::new();
    u.card = Some(CardAnswer::Measured(full(), None));
    for &b in b"help\nstatus\nstats\nbench\ncard\nshot\nfrob\n" {
        if let Some(r) = c.push(b) {
            assert_eq!(answer(r, &mut u, &mut Wall), Err(Stalled));
        }
    }
}

/// Takes the first `left` puts whole, then stalls; counts puts made after the stall.
struct Stalls {
    got: Vec<u8>,
    left: usize,
    stalled: bool,
    after: usize,
}
impl Out for Stalls {
    fn now(&self) -> chimera_hal::Ms {
        chimera_hal::Ms(0)
    }
    fn put(&mut self, b: &[u8]) -> Result<(), Stalled> {
        if self.stalled {
            self.after += 1;
            return Err(Stalled);
        }
        if self.left == 0 {
            self.stalled = true;
            return Err(Stalled);
        }
        self.left -= 1;
        self.got.extend_from_slice(b);
        Ok(())
    }
}

#[test]
fn a_stall_mid_text_ends_the_answer_there() {
    let mut u = Fake::new();
    u.bench = Some("# VOICES\nALG 1\n".into());
    u.stats = Some(Stats {
        audio: audio(),
        loop_avg_us: 1,
        loop_peak_us: 2,
        streams: None,
        usb: None,
        panel: None,
    });
    for req in [
        Request::Help(NoArg),
        Request::Status(NoArg),
        Request::Stats(NoArg),
        Request::Bench(NoArg),
    ] {
        let mut s = Stalls {
            got: Vec::new(),
            left: 1,
            stalled: false,
            after: 0,
        };
        assert_eq!(answer(Ok(req), &mut u, &mut s), Err(Stalled), "{req:?}");
        assert!(s.stalled, "{req:?} stalled");
        assert_eq!(s.after, 0, "{req:?} put after the stall");
        let got = String::from_utf8(s.got).unwrap();
        assert!(
            !got.contains("OK") && !got.contains("ERR"),
            "{req:?}: {got:?}"
        );
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// Up to 200 bytes: 70 % command words, `raw`, spaces, CR and LF; 30 % any byte.
    fn stream(&mut self) -> Vec<u8> {
        const PIECES: [&[u8]; 12] = [
            b"help", b"status", b"stats", b"bench", b"card", b"shot", b"dfu", b"raw", b" ", b"\r",
            b"\n", b"\n",
        ];
        let len = self.below(201);
        let mut v = Vec::with_capacity(len + 8);
        while v.len() < len {
            if self.below(10) < 7 {
                v.extend_from_slice(PIECES[self.below(PIECES.len())]);
            } else {
                v.push(self.next() as u8);
            }
        }
        v.truncate(len);
        v
    }
}

/// The answer with a shot's body cut out: the header, then what follows exactly 153 600 bytes on.
fn strip_shot_body(a: &[u8]) -> String {
    let a = match a.strip_prefix(SHOT_HEADER.as_bytes()) {
        Some(rest) => [SHOT_HEADER.as_bytes(), &rest[153_600..]].concat(),
        None => a.to_vec(),
    };
    String::from_utf8(a).unwrap()
}

#[test]
fn random_streams_never_panic_and_end_each_answer_once() {
    let mut rng = Rng(0x5eed_cafe);
    let mut u = Fake::new();
    u.stats = Some(Stats {
        audio: audio(),
        loop_avg_us: 1,
        loop_peak_us: 2,
        streams: None,
        usb: None,
        panel: None,
    });
    let mut answers = 0;
    for _ in 0..5_000 {
        let mut c = Console::new();
        for b in rng.stream() {
            let Some(r) = c.push(b) else { continue };
            let mut s = Sink(Vec::new());
            answer(r, &mut u, &mut s).unwrap();
            let text = strip_shot_body(&s.0);
            let lines: Vec<&str> = text.lines().collect();
            let last = *lines.last().expect("an answer");
            assert!(last == "OK" || last.starts_with("ERR "), "{text}");
            let terminals = lines
                .iter()
                .filter(|l| **l == "OK" || l.starts_with("ERR "))
                .count();
            assert_eq!(terminals, 1, "{text}");
            assert!(
                text.bytes()
                    .all(|b| b == b'\n' || (0x20..=0x7e).contains(&b)),
                "{text:?}"
            );
            answers += 1;
        }
    }
    assert!(answers > 5_000, "{answers} answers");
}
