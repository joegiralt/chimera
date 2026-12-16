// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The volume and phase times the sweep lines carry.
const STATS: SweepStats = SweepStats {
    spc: 64,
    clusters: 488_281,
    fat_bytes: 1_953_792,
    compare_ms: 210,
    mark_ms: 35,
    count_ms: 104,
};
const TAIL: &str = "spc 64 clusters 488281 fat 1953792 compare 210ms mark 35ms count 104ms";

/// The boot's sweep after `boot`, before `usb_regs`: skipped on a clean
/// mark, or why it ran, what it found or why it stopped, the volume, each
/// phase's time, and whether the mark was cleared.
#[test]
fn status_has_the_sweep_after_boot() {
    let mut u = Fake::new();
    u.sweep = Some(SweepRun::Ran {
        mode: Sweep::DryRun,
        why: Trigger::Owed(Mark::Missing),
        seen: Ok(Swept {
            lost: 93,
            freed: 0,
            stale: true,
            healed: false,
            stats: STATS,
        }),
        then: Then::Kept,
    });
    u.usb_regs = Some(UsbRegs::from_words([0; 6]));
    let mut want = String::new();
    chimera_core::console::write_status(&u.ui, &mut want).unwrap();
    let got = ask(&mut u, "status\n");
    let rest = got.strip_prefix(&want).unwrap();
    assert_eq!(
        rest.lines().next().unwrap(),
        format!("sweep dry-run why missing lost 93 freed 0 stale yes healed no {TAIL} then kept")
    );
    assert!(rest.lines().nth(1).unwrap().starts_with("usb_regs "));
    for (run, line) in [
        (
            SweepRun::Ran {
                mode: Sweep::DryRun,
                why: Trigger::Unread,
                seen: Err((Doubt::Card(StoreError::Timeout), STATS)),
                then: Then::Kept,
            },
            format!("sweep dry-run why unread doubt timeout {TAIL} then kept"),
        ),
        (
            SweepRun::Ran {
                mode: Sweep::Free,
                why: Trigger::Owed(Mark::Dirty),
                seen: Err((Doubt::TooMany(9_000), STATS)),
                then: Then::Kept,
            },
            format!("sweep free why dirty doubt too-many lost 9000 {TAIL} then kept"),
        ),
        (
            SweepRun::Ran {
                mode: Sweep::Free,
                why: Trigger::Owed(Mark::Dirty),
                seen: Ok(Swept {
                    lost: 6,
                    freed: 6,
                    stale: false,
                    healed: false,
                    stats: STATS,
                }),
                then: Then::Failed,
            },
            format!("sweep free why dirty lost 6 freed 6 stale no healed no {TAIL} then failed"),
        ),
        (
            SweepRun::Ran {
                mode: Sweep::Free,
                why: Trigger::Owed(Mark::Missing),
                seen: Err((Doubt::TooLong, STATS)),
                then: Then::GaveUp,
            },
            format!("sweep free why missing doubt too-long {TAIL} then unfinished"),
        ),
        (
            SweepRun::Skipped(Mark::Unfinished),
            "sweep skipped mark unfinished".to_string(),
        ),
        (
            SweepRun::Skipped(Mark::Clean),
            "sweep skipped mark clean".to_string(),
        ),
        (
            SweepRun::Skipped(Mark::Unused),
            "sweep skipped mark unused".to_string(),
        ),
    ] {
        u.sweep = Some(run);
        let got = ask(&mut u, "status\n");
        assert!(got.contains(&format!("\n{line}\n")), "{got}");
    }
}

/// `sweep` asks the next boot: its line, then `OK` (the shell restarts);
/// unsaved changes, a card with no `/CHIMERA` or a card fault are an `ERR`;
/// a build without it says so.
#[test]
fn sweep_asks_the_next_boot() {
    let mut u = Fake::new();
    assert_eq!(ask(&mut u, "sweep\n"), "ERR sweep is not in this build\n");
    for (got, want) in [
        (
            SweepAsk::Requested,
            "sweep asked: the next boot sweeps, restarting\nOK\n",
        ),
        (
            SweepAsk::Unsaved,
            "ERR sweep: unsaved changes, save first\n",
        ),
        (
            SweepAsk::Unused,
            "ERR sweep: the card has no /CHIMERA, nothing to sweep\n",
        ),
        (SweepAsk::Failed(StoreError::NoCard), "ERR sweep: NO CARD\n"),
    ] {
        u.sweep_ask = Some(got);
        assert_eq!(ask(&mut u, "sweep\n"), want);
    }
    assert_eq!(ask(&mut u, "sweep now\n"), "ERR sweep takes no arguments\n");
    assert_eq!(u.sweeps, 5, "a refused line never asks");
    ask(&mut u, "status\n");
    assert_eq!(u.sweeps, 5, "status never asks");
}

/// Doubting boots counted, and the warning once the boot stops sweeping.
#[test]
fn status_warns_once_the_sweep_stopped() {
    let mut u = Fake::new();
    let doubt = |n| SweepRun::Ran {
        mode: Sweep::Free,
        why: Trigger::Owed(if n == 1 {
            Mark::Dirty
        } else {
            Mark::Doubted(n - 1)
        }),
        seen: Err((Doubt::CrossLinked, STATS)),
        then: Then::Doubted(n),
    };
    const WARN: &str = "warn sweep stopped: 3 doubting boots in a row; check the card on a computer, then run sweep";
    u.sweep = Some(doubt(2));
    let got = ask(&mut u, "status\n");
    assert!(
        got.contains(&format!(
            "\nsweep free why doubted 1 doubt cross-linked {TAIL} then doubted 2\n"
        )),
        "{got}"
    );
    assert!(!got.contains("warn "), "{got}");
    u.sweep = Some(doubt(3));
    let got = ask(&mut u, "status\n");
    assert!(got.contains(&format!("then doubted 3\n{WARN}\n")), "{got}");
    u.sweep = Some(SweepRun::Skipped(Mark::Doubted(3)));
    let got = ask(&mut u, "status\n");
    assert!(
        got.contains(&format!("\nsweep skipped mark doubted 3\n{WARN}\n")),
        "{got}"
    );
}

/// The boot's toast when the sweep stopped, and none otherwise.
#[test]
fn a_stopped_sweep_toasts_at_boot() {
    use chimera_core::ui::SWEEP_STOPPED;
    use chimera_core::ui::busy::{ToastStep, toast_fits};
    assert!(toast_fits(SWEEP_STOPPED));
    let mut ui = UiState::new();
    ui.note_sweep(&SweepRun::Skipped(Mark::Clean));
    assert_eq!(ui.step_toast(0), ToastStep::Idle);
    ui.note_sweep(&SweepRun::Skipped(Mark::Doubted(3)));
    assert!(matches!(ui.step_toast(0), ToastStep::Show(l) if l.as_str() == SWEEP_STOPPED));
}

/// Card verbs wait while a library load holds the card's work: no card
/// touched, and the page kept.
#[cfg(feature = "card-put")]
#[test]
fn card_verbs_answer_busy_while_a_library_load_is_pending() {
    let mut u = Fake::new();
    u.ui.start_pending_library_load_for_test();
    assert!(u.ui.card_pending());
    for line in [
        "ls sounds",
        "put /CHIMERA/SOUNDS/S0000002.A 10 0",
        "rm /CHIMERA/SOUNDS/S0000001",
        "get /CHIMERA/SOUNDS/S0000001",
        "ls",
        "put /CHIMERA/PROJECTS/P0000001.A 10 0",
    ] {
        assert_eq!(ask(&mut u, &format!("{line}\n")), "ERR busy\n", "{line}");
    }
    assert_eq!(u.forgotten, 0);
    assert_eq!(ask(&mut u, "status\n").lines().last(), Some("OK"));
}

/// No card in the build: nothing reached it, so nothing is forgotten.
#[cfg(feature = "card-put")]
#[test]
fn rm_without_a_card_forgets_nothing() {
    let mut u = Fake::new();
    assert_eq!(
        ask(&mut u, "rm /CHIMERA/SOUNDS/S0000001\n"),
        "ERR rm is not in this build\n"
    );
    assert_eq!(u.forgotten, 0);
}
