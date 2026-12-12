// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The delay without ORBIT, which has no clock (private #367): cell E of
//! DLY › CHAR and DLY › GRAIN holds no SYNC, and a SYNC stored by an
//! ORBIT build leaves the TIME cell reading the ms that play.

#![cfg(not(feature = "orbit"))]

mod screen;

use chimera_core::dsp::delay::{DelayParams, DelaySync};
use chimera_core::ui::UiState;
use chimera_core::ui::block_def::slot_addr;
use chimera_core::ui::block_registry as reg;
use chimera_hal::{ButtonId, EncoderId};
use screen::{Input, feed};

const TIME: EncoderId = EncoderId::B;
const TIME_SLOT: usize = 1;
const SYNC_SLOT: usize = 4;

/// On DELAY, the TIME cell focused.
fn on_delay() -> UiState {
    let mut ui = screen::stack_ui();
    screen::to_fx(&mut ui, screen::DLY);
    feed(&mut ui, Input::turn(TIME, 1));
    feed(&mut ui, Input::turn(TIME, -1));
    ui
}

#[test]
fn no_sync_cell_and_time_reads_ms() {
    for def in [&reg::DELAY_CHAR, &reg::DELAY_GRAIN] {
        let mut ui = on_delay();
        let ms = ui.cell_text_for_test(TIME_SLOT);
        for _ in 0..2 {
            if ui.page_def().id != def.id {
                feed(&mut ui, Input::press(ButtonId::Edit));
            }
        }
        assert_eq!(ui.page_def().id, def.id);
        assert_eq!(slot_addr(def, SYNC_SLOT, &ui.slot_ctx_for_test()), None);
        // Cell E turned: nothing to flip.
        feed(&mut ui, Input::turn(EncoderId::E, 1));
        assert_eq!(ui.project().perf().fx.delay.sync(), DelaySync::Free);
        // A SYNC an ORBIT build stored plays FREE, and TIME says so.
        let fx = ui.project_mut().edit_fx();
        fx.delay = fx.delay.with(DelayParams::SYNC, DelaySync::Sync.value());
        screen::to_fx(&mut ui, screen::DLY);
        screen::settle(&mut ui);
        assert_eq!(
            ui.cell_text_for_test(TIME_SLOT).as_str(),
            ms.as_str(),
            "{}",
            def.name
        );
    }
}
