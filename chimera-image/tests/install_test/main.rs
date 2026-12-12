// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_image::crc::Crc32;
use chimera_image::slot::{Evidence, SlotPlan, SlotRead, Word, guard, own_words};
use chimera_image::*;

mod boot;
mod cuts;
mod plan;
mod progress;
mod slots;
mod tears;
mod writes;

const SECTOR: usize = 128 * 1024;
const LEN: usize = BANK2_LEN as usize;

/// Fixed-seed xorshift32: every run cuts the same way.
#[derive(Clone)]
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Erase(Bank2Sector),
    Program(u32),
}

/// What a torn erase leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tear {
    /// A prefix of the sector erased, the rest as it was: bits only rise.
    M,
    /// As M, and every word of the sector ECC-flagged, erased ones too.
    GAll,
    /// As M, and one word in eight of the sector ECC-flagged at random,
    /// erased ones too.
    GScatter,
    /// The whole sector 0x00, ECC valid: an H7 erase cut on the unit
    /// (2026-11-16).
    Z,
}

const TEARS: [Tear; 4] = [Tear::M, Tear::GAll, Tear::GScatter, Tear::Z];

/// Bank 2 as flash behaves: erase to 0xFF, program once, and a power cut
/// that tears the op it lands on. A torn program only clears bits (1 -> 0)
/// and may leave the word failing ECC on read, or silently corrected, until
/// it is erased. A second program of a word panics: the installer never
/// does one.
#[derive(Clone)]
struct SimFlash {
    mem: Vec<u8>,
    /// Words whose ECC a tear broke: reads over them fault.
    bad: Vec<bool>,
    /// Words SEC-DED corrected on read (SR2.SNECCERR).
    corrected: Vec<bool>,
    tear: Tear,
    /// Ops left before the power goes; `None` is unlimited.
    budget: Option<usize>,
    dead: bool,
    ops: Vec<Op>,
    rng: Rng,
}

impl SimFlash {
    fn new() -> Self {
        SimFlash {
            mem: vec![0xFF; LEN],
            bad: vec![false; LEN / 32],
            corrected: vec![false; LEN / 32],
            tear: Tear::M,
            budget: None,
            dead: false,
            ops: Vec::new(),
            rng: Rng(0x2545_F491),
        }
    }

    /// The op that would be number `n` tears; it and all after it fail.
    fn cut_after(&mut self, n: usize) {
        self.budget = Some(n);
    }

    /// Power back: unlimited budget, memory as the cut left it.
    fn reboot(&mut self) {
        self.budget = None;
        self.dead = false;
        self.ops.clear();
    }

    /// `true` if this op runs whole, `false` if it is the one the cut tears.
    fn spend(&mut self) -> Result<bool, FlashFail> {
        if self.dead {
            return Err(FlashFail::Timeout);
        }
        match &mut self.budget {
            Some(0) => {
                self.dead = true;
                Ok(false)
            }
            Some(n) => {
                *n -= 1;
                Ok(true)
            }
            None => Ok(true),
        }
    }

    fn image(&self, len: usize) -> &[u8] {
        &self.mem[..len]
    }
}

impl ImageRead for SimFlash {
    fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), ReadFail> {
        let o = off as usize;
        let e = o
            .checked_add(buf.len())
            .filter(|&e| e <= LEN)
            .ok_or(ReadFail)?;
        if e > o && self.bad[o / 32..=(e - 1) / 32].iter().any(|&b| b) {
            return Err(ReadFail);
        }
        buf.copy_from_slice(&self.mem[o..e]);
        Ok(())
    }
}

// SAFETY: test stand-in, not a chip.
unsafe impl Bank2Memory for SimFlash {}

// SAFETY: test stand-in, not a chip.
unsafe impl Flash for SimFlash {
    fn erase(&mut self, s: Bank2Sector) -> Result<(), FlashFail> {
        let whole = self.spend()?;
        self.ops.push(Op::Erase(s));
        let base = (s.addr() - BANK2_BASE) as usize;
        assert!(base + SECTOR <= LEN);
        let n = if whole {
            SECTOR
        } else {
            self.rng.next() as usize % SECTOR
        };
        self.mem[base..base + n].fill(0xFF);
        let words = base / 32..(base + n) / 32;
        self.bad[words.clone()].fill(false);
        self.corrected[words].fill(false);
        if whole {
            return Ok(());
        }
        if self.tear == Tear::Z {
            self.mem[base..base + SECTOR].fill(0);
        } else if self.tear != Tear::M {
            let all = self.tear == Tear::GAll;
            for w in base / 32..(base + SECTOR) / 32 {
                if all || self.rng.next().is_multiple_of(8) {
                    self.bad[w] = true;
                }
            }
        }
        Err(FlashFail::Timeout)
    }

    fn program(&mut self, w: Bank2Word, data: &[u8; 32]) -> Result<(), FlashFail> {
        if self.dead {
            return Err(FlashFail::Timeout);
        }
        let o = (w.get() - BANK2_BASE) as usize;
        assert!(o.is_multiple_of(32) && o + 32 <= LEN);
        let fresh = self.mem[o..o + 32].iter().all(|&b| b == 0xFF)
            && !self.bad[o / 32]
            && !self.corrected[o / 32];
        assert!(fresh, "second program of {:#x}", w.get());
        let whole = self.spend()?;
        self.ops.push(Op::Program(w.get()));
        if whole {
            self.mem[o..o + 32].copy_from_slice(data);
            return Ok(());
        }
        for (m, &d) in self.mem[o..o + 32].iter_mut().zip(data) {
            // Clear a random subset of the bits the program would clear.
            let r = self.rng.next() as u8;
            *m &= d | !r;
        }
        match self.rng.next() % 3 {
            0 => self.bad[o / 32] = true,
            1 => self.corrected[o / 32] = true,
            _ => {}
        }
        Err(FlashFail::Timeout)
    }
}

impl SlotRead for SimFlash {
    fn word(&mut self, addr: u32) -> Word {
        let o = (addr - BANK2_BASE) as usize;
        Word {
            bytes: self.mem[o..o + 32].try_into().unwrap(),
            ecc: self.bad[o / 32],
            corrected: self.corrected[o / 32],
        }
    }
}

/// A staged file in memory; `flip` corrupts one byte from the given read on
/// (a card changing under the writer).
struct Staged {
    bytes: Vec<u8>,
    reads: usize,
    flip: Option<(usize, usize)>,
    fail_from: Option<usize>,
}

impl Staged {
    fn new(bytes: Vec<u8>) -> Self {
        Staged {
            bytes,
            reads: 0,
            flip: None,
            fail_from: None,
        }
    }
}

impl ImageRead for Staged {
    fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), ReadFail> {
        self.reads += 1;
        if self.fail_from.is_some_and(|n| self.reads >= n) {
            return Err(ReadFail);
        }
        if let Some((n, at)) = self.flip
            && self.reads == n
        {
            self.bytes[at] ^= 0x01;
        }
        let o = off as usize;
        let src = o.checked_add(buf.len()).and_then(|e| self.bytes.get(o..e));
        let s = src.ok_or(ReadFail)?;
        buf.copy_from_slice(s);
        Ok(())
    }
}

/// A judge's reads: the header, the body to its first card block's end,
/// then `READ_LEN` a read.
const JUDGE_READS: usize = 2 + (IMAGE_BODY as usize - (READ_LEN - 256)).div_ceil(READ_LEN);

const SEAL_A: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const SEAL_B: [u8; 8] = [9, 10, 11, 12, 13, 14, 15, 16];

fn seal(b: [u8; 8]) -> Seal {
    Seal::new(b).unwrap()
}

/// `body` padded with 0xFF to the one image size, the six slot words in.
fn sealed(body: &[u8], s: [u8; 8]) -> Vec<u8> {
    let mut body = body.to_vec();
    body.resize(IMAGE_BODY as usize, 0xFF);
    for (a, w) in Slot::ALL.into_iter().flat_map(own_words) {
        let o = (a - BANK2_BASE - HEADER_LEN) as usize;
        body[o..o + 32].copy_from_slice(&w);
    }
    let mut c = Crc32::new();
    c.update(&body);
    let h = Header {
        body_len: IMAGE_BODY,
        body_crc: c.finish(),
        door_off: 0x100,
        seal: s,
        version: Version::new("0.2.0 02e440e2"),
    };
    let mut v = h.to_bytes(true).to_vec();
    v.extend_from_slice(&body);
    v
}

fn dense(n: usize, k: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(7) ^ k).collect()
}

/// A body reaching into S2 whose words are mostly erased (0xFF), so the cut
/// loop stays quick: dense runs at the start, around each sector edge and at
/// the end, one word in 64 elsewhere.
fn sparse_3_sector(k: u8) -> Vec<u8> {
    let n = 2 * SECTOR + 4096 - 256;
    let mut b = vec![0xFFu8; n];
    for w in 0..n / 32 {
        let off = 256 + w * 32;
        let near_edge = [0, SECTOR, 2 * SECTOR, 256 + n]
            .iter()
            .any(|&e| off + 512 > e && off < e + 512);
        if near_edge || w % 64 == 0 {
            for (i, x) in b[w * 32..w * 32 + 32].iter_mut().enumerate() {
                *x = (w as u8).wrapping_add(i as u8) ^ k;
            }
        }
    }
    b
}

fn header(img: &[u8]) -> Header {
    Header::parse(img[..256].try_into().unwrap()).unwrap()
}

fn slot_plan(f: &mut SimFlash) -> SlotPlan {
    guard(f, SlotSet::NONE).expect("slots ours")
}

/// The guard, then `install_with` and no progress.
fn install(
    f: &mut SimFlash,
    staged: &mut impl ImageRead,
    want: &Seal,
    buf: &mut [u8; chimera_image::READ_LEN],
) -> Result<Header, InstallFail> {
    let p = slot_plan(f);
    install_with(f, staged, want, buf, &mut (), &p)
}

fn run(flash: &mut SimFlash, img: &[u8], want: &Seal) -> Result<Header, InstallFail> {
    let mut buf = [0u8; chimera_image::READ_LEN];
    install(flash, &mut Staged::new(img.to_vec()), want, &mut buf)
}

/// The plan's erases of S0..S3, in order.
fn low_erases(p: &Plan) -> Vec<Bank2Sector> {
    p.ops()
        .iter()
        .filter_map(|o| match o {
            PlanOp::Erase(s) if s.index() < 4 => Some(*s),
            _ => None,
        })
        .collect()
}

/// An image whose body is 0xFF bar the six slot words and two words in
/// each of S4..S7, near its start and its end (clear of the reserves and
/// markers), so a torn erase there leaves old bytes as a reinstall's would.
/// An install is a handful of ops, so every pair of tears can be tried.
fn img(s: [u8; 8]) -> Vec<u8> {
    let mut body = vec![0xFFu8; IMAGE_BODY as usize];
    for sector in 4..8 {
        for off in [0x800, SECTOR - 0x40] {
            let o = sector * SECTOR + off - HEADER_LEN as usize;
            for (i, b) in body[o..o + 32].iter_mut().enumerate() {
                *b = (i as u8).wrapping_mul(13) ^ s[0] ^ sector as u8;
            }
        }
    }
    sealed(&body, s)
}

/// The staged file, borrowed.
struct Img<'a>(&'a [u8]);

impl ImageRead for Img<'_> {
    fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), ReadFail> {
        let o = off as usize;
        let src = o.checked_add(buf.len()).and_then(|e| self.0.get(o..e));
        buf.copy_from_slice(src.ok_or(ReadFail)?);
        Ok(())
    }
}

/// An install planned from the guard's evidence; `Err` if the guard refused.
fn guarded(f: &mut SimFlash, img: &[u8], s: [u8; 8]) -> Result<Result<Header, InstallFail>, Slot> {
    let p = guard(f, SlotSet::NONE).map_err(|e| e.0)?;
    Ok(install_with(
        f,
        &mut Img(img),
        &seal(s),
        &mut [0u8; chimera_image::READ_LEN],
        &mut (),
        &p,
    ))
}

/// A unit that installed `s`'s image uncut.
fn installed(s: [u8; 8]) -> SimFlash {
    installed_with(&img(s))
}

/// A unit that installed `img` uncut.
fn installed_with(img: &[u8]) -> SimFlash {
    let mut f = SimFlash::new();
    assert!(guarded(&mut f, img, header(img).seal).unwrap().is_ok());
    f.ops.clear();
    f
}

/// A cut that tears op `n` of a guarded install of `img`, then power back.
fn cut(f: &mut SimFlash, n: usize, img: &[u8], seed: u32) {
    f.rng = Rng(seed | 1);
    f.cut_after(n);
    guarded(f, img, header(img).seal)
        .expect("slots ours before the cut")
        .ok();
    f.reboot();
}

/// After whatever came before, the guard reads both slots ours and an
/// install ends open with exactly the image.
fn ends_open(f: &mut SimFlash, img: &[u8], what: &str) {
    let s = header(img).seal;
    let r = guarded(f, img, s).unwrap_or_else(|s| panic!("{s:?} foreign: {what}"));
    assert!(r.is_ok(), "{what}: {r:?}");
    assert!(Door::open(f, &seal(s)).is_ok(), "{what}");
    assert_eq!(f.image(img.len()), img, "{what}");
    for s in Slot::ALL {
        assert_eq!(guard(f, SlotSet::NONE).unwrap().evidence(s), Evidence::Tag);
    }
}

/// Ops of an uncut install over `f`.
fn ops_in_full_install(f: &SimFlash, img: &[u8]) -> usize {
    full_install_ops(f, img).len()
}

/// The ops of an uncut install of `img` over `f`, in order.
fn full_install_ops(f: &SimFlash, img: &[u8]) -> Vec<Op> {
    let mut f = f.clone();
    f.ops.clear();
    assert!(guarded(&mut f, img, header(img).seal).unwrap().is_ok());
    f.ops
}
