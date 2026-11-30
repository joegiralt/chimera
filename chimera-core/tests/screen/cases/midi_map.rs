// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // MIDI MAP (spec § 8.2): every kind of control, a dead target, the
    // bar on the relative encoder, spelled out with its range and echo.
    #[cfg(feature = "midi-map")]
    ("midi_map_mixed", midi_map_mixed),
    // MIDI MAP's row 0 (ADR 0226): the Part's controller map, NONE, B to
    // pick, EDIT to save.
    #[cfg(feature = "midi-map")]
    ("midi_map_pick", |ui| {
        midi_map_mixed(ui);
        feed(ui, Input::turn(EncoderId::A, -6));
    }),
    // MIDI MAP with controller map EC4 picked (ADR 0226, 0255): row 0
    // names it, its rows (one shadowed by the Sound's CC 74) above the
    // Sound's, the bar on its first row.
    #[cfg(feature = "midi-map")]
    ("midi_map_layer", midi_map_layer),
    #[cfg(feature = "midi-map")]
    ("midi_map_layer_row0", |ui| {
        midi_map_layer(ui);
        feed(ui, Input::turn(EncoderId::A, -1));
    }),
    // A flat controller map (ADR 0323) on an INIT VA Part: ENV and LFO
    // rows live, ALGO's rows dimmed, the bar on the first dimmed one.
    #[cfg(feature = "midi-map")]
    ("midi_map_flat", |ui| midi_map_flat(ui, 9)),
    // The same map at 40 rows, the bar on `+ NEW BINDING` past them and
    // the Sound's rows: it adds to the map.
    #[cfg(feature = "midi-map")]
    ("midi_map_flat_new", |ui| midi_map_flat(ui, 40)),
    // MIDI MAP's last row (ADR 0288): `+ NEW BINDING` under INIT's map,
    // the bar on it, EDIT to point at a cell.
    #[cfg(feature = "midi-map")]
    ("midi_map_new_row", |ui| {
        init_part(ui, PartId::ALL[0]);
        midi_map_new_row(ui);
    }),
    // Pointing from it (ADR 0288): PIT, FINE turned to point at it, NEW
    // BINDING in the value's place, EDIT BINDS  MENU CANCELS under it.
    #[cfg(feature = "midi-map")]
    ("midi_map_pointing", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_pitch(ui, EngineType::Algo);
        midi_map_new_row(ui);
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::turn(EncoderId::B, 1));
    }),
    // INIT Algo's PIT, FINE bound to a PICKUP CC that waits below it: the
    // focus band says which way to turn (spec § 8.3).
    #[cfg(feature = "midi-map")]
    ("pickup_hint", pickup_hint),
];
