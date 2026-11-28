// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "../common/mod.rs"]
mod common;
use chimera_core::boot::{BootAction, BootSeen, UsbRegs};
use chimera_core::clock_plan::SiliconRev;
use chimera_core::console::{
    Bank2Answer, Bank2Audio, Bank2Fail, Bank2Refusal, CardAnswer, CardFail, CardSpeed, Colours,
    Command, Console, FlashPeek, FlashRegs, Hands, NoArg, Out, PerMille, QUEUE, Request,
    SHOT_HEADER, Stalled, Stats, StormKinds, StreamTally, SweepAsk, UsbTally, answer, check_staged,
    installed,
};
use chimera_core::perf::load::{AudioStats, Peaks};
use chimera_core::reset::ResetCause;
use chimera_core::ui::UiState;
use chimera_hal::store::{
    Doubt, Mark, StoreError, Sweep, SweepRun, SweepStats, Swept, Then, Trigger,
};
use chimera_hal::units::{Micros, Millis};
use common::console_fake::{Fake, Sink, ask};

fn audio() -> AudioStats {
    AudioStats::new(
        SiliconRev::V,
        chimera_core::board::BoardId::Lqfp176,
        480_000_000,
        ResetCause::Watchdog,
    )
}

/// Every phase measured.
fn full() -> CardSpeed {
    use chimera_core::console::{CardInfo, CardKind, Files, Latency, Load, Throughput};
    let tp = Some(Throughput {
        bytes: 1_440_000,
        us: 1_000_000,
    });
    CardSpeed {
        seed: 7,
        card: Some(CardInfo {
            kind: CardKind::Sdhc,
            bytes: 15_931_539_456,
            free_bytes: Some(15_000_000_000),
        }),
        files: Some(Files::default()),
        seq: [tp; 3],
        random: Some(Latency::default()),
        interleaved: tp,
        // A p95 round of 8 × 4 KB in 1 ms: 32.8 MB/s, 455 streams at half.
        rounds: Some(Latency {
            p95_us: 1_000,
            ..Latency::default()
        }),
        load: Some(Load::default()),
        overruns: 0,
    }
}

use chimera_core::bank2::{Bank2Status, Version};
use chimera_image::{Bank2Sector, Bank2Word, FlashAt, FlashFail, Header, InstallFail, Verdict};

mod bank2_answers;
mod card;
mod help;
mod spec;
mod stalls;
mod stats;
mod status;
mod sweep;

mod hands;
