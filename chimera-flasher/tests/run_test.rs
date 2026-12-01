// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The flasher's run against a fake bank 1 and card (ADR 0344, spec § 8.1).

mod fakes;

use chimera_flasher::{Io, Outcome, run};
use chimera_hal::store::Extents;
use chimera_hal::units::FileBlock;
use chimera_image::bank1::{AbortWhy, Bank1Mark, Bank1Sector, ImageCrc};
use chimera_image::flasher::{Mode, Plan};
use embedded_sdmmc::Block;
use fakes::{
    FakeBar, FakeCard, FakeClock, FakeFlash, FakeMarks, Op, Time, crc, image, plan, runs_for,
};

/// ORBIT's image, and the one on the unit before: 24 over a multiple of 32.
const LEN: usize = 908_952;
/// The default build's: 16 over.
const DEFAULT_LEN: usize = 893_776;

struct Rig {
    time: Time,
    old: Vec<u8>,
    new: Vec<u8>,
    runs: Extents,
    card: FakeCard,
    flash: FakeFlash,
    bar: FakeBar,
    marks: FakeMarks,
    clock: FakeClock,
}

impl Rig {
    fn new(len: usize, pieces: u32) -> Rig {
        let time = Time::default();
        let old = image(LEN - 4096, 7);
        let new = image(len, 11);
        let runs = runs_for(len, pieces);
        Rig {
            card: FakeCard::holding(&time, &new, &runs),
            flash: FakeFlash::holding(&time, &old),
            bar: FakeBar::default(),
            marks: FakeMarks::default(),
            clock: FakeClock::new(&time),
            time,
            old,
            new,
            runs,
        }
    }

    fn plan(&self, mode: Mode) -> Plan {
        plan(mode, &self.new, &self.runs)
    }

    fn go(&mut self, plan: &Plan) -> Outcome {
        let mut buffer: [Block; 8] = core::array::from_fn(|_| Block::new());
        run(
            plan,
            Io {
                card: &mut self.card,
                flash: &mut self.flash,
                bar: &mut self.bar,
                marks: &mut self.marks,
                clock: &mut self.clock,
                buffer: &mut buffer,
            },
        )
    }

    /// Sector 3's first block reads bad `reads` more times after the dry
    /// run's (`u32::MAX`: always): the write phase's card fault.
    fn fail_sector_3(&mut self, reads: u32) {
        if reads == 0 {
            return;
        }
        let lba = self.lba_of(Bank1Sector::S3.offset() / 512);
        self.card.late.push((lba, reads));
    }

    /// File block `block`'s device block.
    fn lba_of(&self, block: u32) -> u32 {
        let (lba, _) = self
            .runs
            .locate(FileBlock::new(block))
            .expect("in the file");
        lba.get()
    }

    fn holds(&self, image: &[u8]) -> bool {
        self.flash.mem[..image.len()] == *image
    }

    fn marks(&self) -> Vec<Bank1Mark> {
        self.marks.all.clone()
    }
}

#[test]
fn a_clean_run_writes_the_image_with_the_vector_word_last() {
    let mut rig = Rig::new(LEN, 1);
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Done);
    assert!(rig.holds(&rig.new.clone()));
    assert_eq!(rig.flash.ops.last(), Some(&Op::Program(0)));
    assert_eq!(
        rig.flash
            .ops
            .iter()
            .filter(|op| **op == Op::Program(0))
            .count(),
        1
    );
    assert_eq!(rig.flash.ops[0], Op::Erase(Bank1Sector::S1));
    assert_eq!(
        rig.marks(),
        [Bank1Mark::Writing, Bank1Mark::Done(crc(&rig.new))]
    );
    assert_eq!(rig.bar.last, 1000);
    assert!(!rig.bar.went_back);
}

#[test]
fn the_watchdog_is_kicked_within_50_ms_on_every_path() {
    for (pieces, card_fails) in [(1, 0), (32, 1)] {
        let mut rig = Rig::new(LEN, pieces);
        rig.flash.erase_us = 4_000_000;
        rig.flash.program_us = 260;
        rig.fail_sector_3(card_fails);
        let plan = rig.plan(Mode::Install);
        assert_eq!(rig.go(&plan), Outcome::Done);
        assert!(
            rig.time.worst_gap() <= 50_000,
            "{pieces} runs: {} us between kicks",
            rig.time.worst_gap()
        );
    }
}

#[test]
fn a_dry_run_reads_everything_and_writes_nothing() {
    let mut rig = Rig::new(LEN, 5);
    let plan = rig.plan(Mode::Dry);
    assert_eq!(rig.go(&plan), Outcome::Dry);
    assert!(rig.flash.ops.is_empty());
    assert!(!rig.flash.unlocked);
    assert!(rig.holds(&rig.old.clone()));
    assert_eq!(rig.marks.all, [Bank1Mark::Dry(crc(&rig.new))]);
}

#[test]
fn every_dry_failure_aborts_before_any_erase() {
    type Spoil = fn(&mut Rig, &mut Plan);
    let cases: [(Spoil, AbortWhy); 4] = [
        (|rig, _| rig.card.init_fails = true, AbortWhy::CardInit),
        (
            |rig, _| rig.card.bad.push((2048 + 700, 1)),
            AbortWhy::CardRead,
        ),
        (
            |_, plan| *plan = with_crc(plan, ImageCrc::new(plan.crc().get() ^ 1)),
            AbortWhy::Crc,
        ),
        (
            |rig, plan| {
                let at = rig.runs.first().get() as usize * 512;
                rig.card.disk[at..at + 8].fill(0xFF);
                let mut spoilt = rig.new.clone();
                spoilt[..8].fill(0xFF);
                *plan = with_crc(plan, crc(&spoilt));
            },
            AbortWhy::Vectors,
        ),
    ];
    for (spoil, why) in cases {
        let mut rig = Rig::new(LEN, 3);
        let mut plan = rig.plan(Mode::Install);
        spoil(&mut rig, &mut plan);
        assert_eq!(rig.go(&plan), Outcome::Aborted(why));
        assert!(rig.flash.ops.is_empty(), "{why:?}");
        assert!(rig.holds(&rig.old.clone()));
        assert_eq!(rig.marks(), [Bank1Mark::Aborted(why)]);
    }
}

#[test]
fn a_card_error_once_mid_write_is_retried() {
    let mut rig = Rig::new(LEN, 4);
    rig.fail_sector_3(1);
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Done);
    assert!(rig.holds(&rig.new.clone()));
    let s3 = Op::Erase(Bank1Sector::S3);
    assert_eq!(rig.flash.ops.iter().filter(|op| **op == s3).count(), 2);
}

#[test]
fn a_card_error_always_fails_with_the_vectors_erased() {
    let mut rig = Rig::new(LEN, 4);
    rig.fail_sector_3(u32::MAX);
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Failed);
    assert!(rig.flash.mem[..32].iter().all(|&byte| byte == 0xFF));
    assert!(rig.bar.failed);
    assert_eq!(rig.marks(), [Bank1Mark::Writing]);
}

#[test]
fn a_card_wedged_mid_write_is_initialised_again_before_the_retry() {
    let mut dry = Rig::new(LEN, 2);
    let plan = dry.plan(Mode::Dry);
    assert_eq!(dry.go(&plan), Outcome::Dry);
    let mut rig = Rig::new(LEN, 2);
    // A few reads into the write phase.
    rig.card.wedge_at = Some(dry.card.reads + 40);
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Done);
    assert!(rig.holds(&rig.new.clone()));
    assert_eq!(
        rig.card.inits, 2,
        "once for the dry run, once before the retry"
    );
}

#[test]
fn flash_errors_and_ecc_are_retried_per_sector() {
    let mut rig = Rig::new(LEN, 1);
    rig.flash.erase_fails.push((Bank1Sector::S2, 2));
    rig.flash.program_fails.push((0x4_0000 + 64, 1));
    rig.flash.ecc.push((0x6_0000 + 96, 1));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Done);
    assert!(rig.holds(&rig.new.clone()));
}

#[test]
fn a_sector_that_never_takes_fails_after_three_tries() {
    let mut rig = Rig::new(LEN, 1);
    rig.flash.program_fails.push((0x8_0000, 3));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Failed);
    let s5 = Op::Erase(Bank1Sector::S5);
    assert_eq!(rig.flash.ops.iter().filter(|op| **op == s5).count(), 3);
    assert!(rig.flash.mem[..32].iter().all(|&byte| byte == 0xFF));
}

#[test]
fn odd_lengths_pad_with_ff_and_span_their_sectors() {
    for len in [32, 33, 513, 131_072, 131_073, DEFAULT_LEN, LEN, 917_503] {
        let mut rig = Rig::new(len, 2.min(len.div_ceil(512) as u32));
        let plan = rig.plan(Mode::Install);
        assert_eq!(rig.go(&plan), Outcome::Done, "{len}");
        assert!(rig.holds(&rig.new.clone()), "{len}");
        let pad_end = len.next_multiple_of(32);
        assert!(
            rig.flash.mem[len..pad_end].iter().all(|&byte| byte == 0xFF),
            "{len}"
        );
        let erases = rig
            .flash
            .ops
            .iter()
            .filter(|op| matches!(op, Op::Erase(_)))
            .count();
        assert_eq!(erases, len.div_ceil(131_072), "{len}");
    }
}

/// `plan` with another CRC: the host's, wrong.
fn with_crc(plan: &Plan, crc: ImageCrc) -> Plan {
    Plan::new(
        plan.mode(),
        plan.len(),
        crc,
        plan.cpu(),
        plan.spi_kernel(),
        *plan.ext(),
    )
    .expect("the same runs")
}

fn count(ops: &[Op], op: Op) -> usize {
    ops.iter().filter(|seen| **seen == op).count()
}

/// A sector word's offset: sector 3's third.
const IN_S3: u32 = 0x4_0000 + 64;

#[test]
fn an_ecc_error_in_the_whole_images_crc_writes_s1_again() {
    let mut rig = Rig::new(LEN, 1);
    // Its sector's read-back passes; the whole image's CRC meets the error.
    rig.flash.late_ecc.push((IN_S3, 1));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Done);
    assert!(rig.holds(&rig.new.clone()));
    assert_eq!(count(&rig.flash.ops, Op::Erase(Bank1Sector::S1)), 2);
    assert_eq!(rig.flash.ops.last(), Some(&Op::Program(0)));
}

#[test]
fn a_whole_image_crc_that_never_holds_fails_with_the_vectors_erased() {
    let mut rig = Rig::new(LEN, 1);
    rig.flash.late_flip.push((IN_S3, u32::MAX));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Failed);
    assert!(rig.flash.mem[..32].iter().all(|&byte| byte == 0xFF));
    assert_eq!(count(&rig.flash.ops, Op::Erase(Bank1Sector::S1)), 3);
    assert_eq!(count(&rig.flash.ops, Op::Program(0)), 0, "no vector word");
    assert!(rig.bar.failed);
    assert_eq!(rig.marks(), [Bank1Mark::Writing]);
}

#[test]
fn a_vector_word_that_fails_once_is_written_again_over_an_erased_s1() {
    let mut rig = Rig::new(LEN, 1);
    rig.flash.program_fails.push((0, 1));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Done);
    assert!(rig.holds(&rig.new.clone()));
    assert_eq!(count(&rig.flash.ops, Op::Erase(Bank1Sector::S1)), 2);
    assert_eq!(count(&rig.flash.ops, Op::Program(0)), 2);
    assert_eq!(rig.flash.ops.last(), Some(&Op::Program(0)));
}

#[test]
fn a_vector_word_that_never_takes_fails_with_the_vectors_erased() {
    let mut rig = Rig::new(LEN, 1);
    rig.flash.program_fails.push((0, u32::MAX));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Failed);
    assert!(rig.flash.mem[..32].iter().all(|&byte| byte == 0xFF));
    assert_eq!(count(&rig.flash.ops, Op::Program(0)), 3);
}

#[test]
fn a_vector_word_that_lands_wrong_every_try_is_erased_before_failed() {
    let mut rig = Rig::new(LEN, 1);
    rig.flash.program_wrong.push((0, u32::MAX));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Failed);
    assert_eq!(count(&rig.flash.ops, Op::Program(0)), 3);
    // The last try's word took, wrong: S1 erased once more after it.
    assert_eq!(rig.flash.ops.last(), Some(&Op::Erase(Bank1Sector::S1)));
    assert!(rig.flash.mem[..32].iter().all(|&byte| byte == 0xFF));
    assert!(rig.bar.failed);
}

#[test]
fn an_erase_past_its_bound_is_waited_out_before_its_retry() {
    let mut rig = Rig::new(LEN, 1);
    // 8 s against the 6 s bound, once: the fake refuses any CR1 write while
    // the controller is busy.
    rig.flash.slow_erases.push((2, 1));
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Done);
    assert!(rig.holds(&rig.new.clone()));
    assert_eq!(count(&rig.flash.ops, Op::Erase(Bank1Sector::S2)), 2);
    assert!(rig.time.worst_gap() <= 50_000);
}

#[test]
fn a_controller_stuck_busy_fails_with_nothing_more_started() {
    let mut rig = Rig::new(LEN, 1);
    rig.flash.stuck = Some(Bank1Sector::S2);
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Failed);
    assert_eq!(rig.flash.ops.last(), Some(&Op::Erase(Bank1Sector::S2)));
    assert_eq!(count(&rig.flash.ops, Op::Erase(Bank1Sector::S2)), 1);
    assert!(rig.flash.mem[..32].iter().all(|&byte| byte == 0xFF));
    assert!(rig.bar.failed);
    assert!(rig.time.worst_gap() <= 50_000);
}

/// What a power cut leaves, as bootloader 1.09 meets it.
#[derive(Debug, PartialEq, Eq)]
enum Boots {
    /// The old image, whole.
    Old,
    /// The new image, whole.
    New,
    /// SP and reset erased or torn: it faults, and the menu recovers it.
    Never,
    /// A valid vector table over a body that isn't its own: never allowed.
    Partial,
}

fn boots(mem: &[u8], old: &[u8], new: &[u8]) -> Boots {
    let head = &mem[..32];
    if head == &old[..32] {
        return if mem[..old.len()] == *old {
            Boots::Old
        } else {
            Boots::Partial
        };
    }
    if head == &new[..32] {
        return if mem[..new.len()] == *new {
            Boots::New
        } else {
            Boots::Partial
        };
    }
    Boots::Never
}

#[test]
fn a_power_cut_at_any_op_never_leaves_a_bootable_partial_image() {
    // Two sectors and a bit: S1 with the vector word, a second erase
    // before S1 is written, a short last sector. Every erase, the first
    // and last 40 ops and every 11th between are cut (each cut copies
    // 900 KB of fake flash). A torn erase here takes the vectors with it;
    // one that spares them is `a_torn_s1_erase_that_spares_the_vectors…`.
    let len = 2 * 131_072 + 1_000;
    let mut clean = Rig::new(len, 3);
    clean.flash.erase_us = 200;
    let plan = clean.plan(Mode::Install);
    assert_eq!(clean.go(&plan), Outcome::Done);
    let ops = clean.flash.ops.clone();
    let total = ops.len();
    let cuts = (0..total).filter(|&cut| {
        matches!(ops[cut], Op::Erase(_)) || cut < 40 || cut + 40 >= total || cut % 11 == 0
    });
    for cut in cuts {
        let mut rig = Rig::new(len, 3);
        rig.flash.erase_us = 200;
        rig.flash.cut = Some(cut);
        let plan = rig.plan(Mode::Install);
        let _: Outcome = rig.go(&plan);
        let left = rig.flash.snapshot.clone().expect("cut reached");
        let verdict = boots(&left, &rig.old, &rig.new);
        assert_eq!(verdict, Boots::Never, "cut at op {cut} of {total}");
    }
}

#[test]
fn a_power_cut_around_the_padded_last_word_never_boots() {
    // The release images, each ending in a padded word: every erase, the
    // 4 ops before the padded word, its own and the 4 after, and the last 2.
    for len in [DEFAULT_LEN, LEN] {
        let padded = u32::try_from(len / 32 * 32).expect("in bank 1");
        assert!(!len.is_multiple_of(32));
        let mut clean = cut_rig(len, None, false);
        assert_eq!(boots(&clean.flash.mem, &clean.old, &clean.new), Boots::New);
        let ops = std::mem::take(&mut clean.flash.ops);
        assert_eq!(count(&ops, Op::Program(padded)), 1, "{len}");
        let at = ops.iter().position(|op| *op == Op::Program(padded));
        let at = at.expect("the padded word is programmed");
        let cuts = (0..ops.len()).filter(|&cut| {
            matches!(ops[cut], Op::Erase(_)) || cut.abs_diff(at) <= 4 || cut + 2 >= ops.len()
        });
        for cut in cuts {
            let rig = cut_rig(len, Some(cut), false);
            let left = rig.flash.snapshot.as_ref().expect("cut reached");
            let verdict = boots(left, &rig.old, &rig.new);
            assert_eq!(verdict, Boots::Never, "{len}: cut at op {cut}");
        }
    }
}

#[test]
fn a_bank_that_wont_unlock_aborts_with_nothing_started() {
    let mut rig = Rig::new(LEN, 2);
    rig.flash.unlock_fails = true;
    let plan = rig.plan(Mode::Install);
    assert_eq!(rig.go(&plan), Outcome::Aborted(AbortWhy::Flash));
    assert!(rig.flash.ops.is_empty());
    assert!(rig.holds(&rig.old.clone()));
    assert_eq!(rig.marks(), [Bank1Mark::Aborted(AbortWhy::Flash)]);
}

/// The power-cut sweep's run: two sectors and a bit, in three runs.
fn sweep_rig(cut: Option<usize>, torn_keeps_head: bool) -> Rig {
    cut_rig(2 * 131_072 + 1_000, cut, torn_keeps_head)
}

/// A run of a `len` image in three runs, cut at op `cut`.
fn cut_rig(len: usize, cut: Option<usize>, torn_keeps_head: bool) -> Rig {
    let mut rig = Rig::new(len, 3);
    rig.flash.erase_us = 200;
    rig.flash.cut = cut;
    rig.flash.torn_keeps_head = torn_keeps_head;
    let plan = rig.plan(Mode::Install);
    let _: Outcome = rig.go(&plan);
    rig
}

#[test]
fn a_cut_after_the_vector_word_boots_the_new_image() {
    // Power lost after the last op, before `Done` is marked: flash already
    // holds the whole new image, vector word last.
    let rig = sweep_rig(None, false);
    assert_eq!(rig.marks().last(), Some(&Bank1Mark::Done(crc(&rig.new))));
    assert_eq!(boots(&rig.flash.mem, &rig.old, &rig.new), Boots::New);
}

#[test]
fn a_torn_s1_erase_that_spares_the_vectors_is_the_one_partial_image() {
    // Hardware, not the order: an erase cut short can leave S1's first word
    // whole over a body partly erased (spec § 11). Only a cut in S1's
    // erase can; every other cut leaves the vectors erased.
    let ops = sweep_rig(None, true).flash.ops;
    for (cut, op) in ops.iter().enumerate() {
        let rig = sweep_rig(Some(cut), true);
        let left = rig.flash.snapshot.clone().expect("cut reached");
        let verdict = boots(&left, &rig.old, &rig.new);
        let want = if *op == Op::Erase(Bank1Sector::S1) {
            Boots::Partial
        } else {
            Boots::Never
        };
        assert_eq!(verdict, want, "cut at op {cut}: {op:?}");
        if cut > 60 {
            break;
        }
    }
}

#[test]
fn the_gates_pull_holds_three_seconds_where_asked() {
    use chimera_image::flasher::PullAt;
    for at in [PullAt::Erased, PullAt::Mid, PullAt::Vectors] {
        let mut plain = Rig::new(LEN, 1);
        let plan = plain.plan(Mode::Install);
        assert_eq!(plain.go(&plan), Outcome::Done);
        let mut held = Rig::new(LEN, 1);
        let plan = held.plan(Mode::Install).with_pull(at);
        assert_eq!(held.go(&plan), Outcome::Done);
        let extra = held.time.now() - plain.time.now();
        assert!(
            (3_000_000..3_100_000).contains(&extra),
            "{at:?}: {extra} us"
        );
        assert!(held.time.worst_gap() <= 50_000);
    }
}
