// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

mod audio;
mod console;
mod controls;
mod display;
#[cfg(feature = "midi")]
mod midi;
#[cfg(test)]
mod qa;

use chimera_core::console::Served;
use chimera_core::dsp::algo::engine::FormantView;
use chimera_core::orbit::runner::orbit_buffer;
use chimera_core::project::arena::{ARENA_BYTES, ArenaWriter};
use chimera_core::project::{LOAD_ACK_TIMEOUT_MS, LOAD_LINK};
use chimera_core::scope::scope_buffer;
use chimera_core::source_table::{SOURCE_TABLE, SourceTable};
use chimera_core::storage::{Card, SystemSettings, SystemSync};
use chimera_core::triple::TripleBuffer;
use chimera_core::ui::UiState;
use chimera_core::ui::animation::Pacer;
use chimera_core::ui::busy::{ToastStep, draw_busy, draw_toast};
use chimera_core::ui::perf::PerfTracker;
use chimera_core::ui::settings::CardCx;
use chimera_desktop::store::{DirStore, sim_card};
use chimera_hal::card_bus::CardBus;
use chimera_hal::store::Store;
use chimera_hal::{ChimeraDisplay, MidiChannel, MidiNote, Ms, Velocity};
use console::DeskUnit;
use controls::DesktopControls;
use display::DesktopDisplay;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

/// SYSTEM and its theme, then step 2: the last project, or NEW and why.
fn boot<S: Store>(
    ui: &mut UiState,
    card: &mut Card,
    store: &mut S,
) -> (SystemSync, SystemSettings) {
    // No card or a card fault shows at the project's boot; a SYSTEM
    // file that can't be read, after it.
    let (sync, settings, system) = SystemSync::boot(card, store);
    ui.set_theme(settings.theme);
    ui.set_midi(settings.midi);
    ui.boot_project(card, store, settings.last_project);
    ui.show_system_note(system);
    (sync, settings)
}

/// The card model (slice 1 § 10.5): the rings, the registry, the bus and
/// counters, and the card thread serving the rings from the sim's card at
/// `CHIMERA_CARD_LATENCY` (`m1`, `slow`, `zero`), faulting at
/// `CHIMERA_CARD_FAULT=after:N`. Leaked: one a process.
fn card_model() -> (audio::DeskStreams, &'static CardBus) {
    use chimera_core::stream::registry::StreamRegistry;
    use chimera_core::stream::ring::{Rings, ThirdSlots};
    use chimera_core::stream::stats::StreamStats;
    use chimera_desktop::card_stream::{CardStream, FaultAfter, Latency, spawn};
    let latency = Latency::from_env().unwrap_or_else(|| {
        eprintln!("CHIMERA_CARD_LATENCY: m1, slow or zero; m1");
        Latency::M1
    });
    let fault = FaultAfter::from_env().unwrap_or_else(|| {
        eprintln!("CHIMERA_CARD_FAULT: after:N; none");
        FaultAfter::NEVER
    });
    let reg: &'static StreamRegistry = Box::leak(Box::new(StreamRegistry::new()));
    let bus: &'static CardBus = Box::leak(Box::new(CardBus::new()));
    let stats: &'static StreamStats = Box::leak(Box::new(StreamStats::new()));
    let blocks: &'static AtomicU32 = Box::leak(Box::new(AtomicU32::new(0)));
    let rings: &'static Rings = Box::leak(Box::new(Rings::new()));
    let third: &'static ThirdSlots = Box::leak(Box::new(ThirdSlots::new()));
    let (audio, card) = rings.sides(third).expect("fresh rings");
    let store = DirStore::new(sim_card());
    spawn(
        CardStream::new(card, reg, store, (bus, stats), (latency, fault)),
        blocks,
    );
    let st = audio::DeskStreams {
        audio,
        reg,
        bus,
        stats,
        blocks,
        t0: Instant::now(),
    };
    (st, bus)
}

/// A lap of the sim's loop: near 30 Hz.
const LAP: Duration = Duration::from_millis(33);

fn main() {
    // CHIMERA_HEADLESS=1: no window, no audio device, no MIDI input; the
    // console (`shot`) is the only way in. For the editor's end-to-end tests.
    let headless = std::env::var("CHIMERA_HEADLESS").as_deref() == Ok("1");
    let mut display = DesktopDisplay::new(headless);
    let mut controls = DesktopControls::new();
    let (scope_w, mut scope_r) = Box::leak(Box::new(scope_buffer())).split();
    let (orbit_w, mut orbit_r) = Box::leak(Box::new(orbit_buffer())).split();
    let no_views = [FormantView::NONE; chimera_core::hw::MAX_PARTS];
    let (formant_w, mut formant_r) =
        Box::leak(Box::new(TripleBuffer::new(no_views, no_views, no_views))).split();
    let (desk_streams, bus) = card_model();
    let streams = desk_streams.reg;
    let mut audio =
        audio::DesktopAudio::new(scope_w, orbit_w, formant_w, Some(desk_streams), headless);
    #[cfg(feature = "midi")]
    if let Some(name) = midi::midi_out_arg(std::env::args().skip(1)) {
        audio::connect_midi_out(&name);
    }

    let mut ui = UiState::with_arena(leaked_arena(&SOURCE_TABLE), leaked_kits());
    ui.project_mut().set_gate_clock(gate_ms);
    // Streamed sources' files, registered as on the chip (slice 1 § 5.5).
    ui.project_mut().set_streams(streams);
    // QA of the labels a closed bank 2 shows (ADR 0141); the desktop plays
    // everything either way. Unset, it has no bank 2, which reads as open.
    if std::env::var("CHIMERA_BANK2").as_deref() == Ok("closed") {
        ui.set_bank2(chimera_core::bank2::Bank2Status::Empty);
    }

    // Boot: SYSTEM and the last project behind the splash, held 1 s from
    // first light as on the chip; then the splash again in the card's theme.
    let first_light = std::time::Instant::now();
    display.set_theme(&ui.theme());
    let _ = chimera_core::ui::splash::draw(&mut display);
    display.flush();
    let mut store = DirStore::new(sim_card()).with_bus(bus);
    let mut card = Card::new();
    let (mut sync, mut settings) = boot(&mut ui, &mut card, &mut store);
    // The Yellow Sign ignores INVERT (`splash_palette`).
    display.set_splash_theme(&ui.theme());
    let _ = chimera_core::ui::splash::draw(&mut display);
    display.flush();
    display.set_theme(&ui.theme());
    std::thread::sleep(std::time::Duration::from_secs(1).saturating_sub(first_light.elapsed()));
    let mut perf = PerfTracker::new();
    // The held key and the channel it was sent on, so its note-off follows
    // it even if the selected Part changes while it is held.
    let mut current_note: Option<(MidiChannel, MidiNote)> = None;
    let mut octave: i8 = 0; // -2 to +2
    let mut frame_start = Instant::now();
    // The loop runs near 30 Hz; animation at UI_FPS.
    let (mut pacer, _) = Pacer::start(Ms(first_light.elapsed().as_millis() as u32));
    // The toast's clock, read after the card work, as the firmware's is.
    let mut toast_at = Instant::now();

    // CHIMERA_CONSOLE=<host:port> moves it, so a test's sim never meets yours.
    let console_addr = std::env::var("CHIMERA_CONSOLE").unwrap_or_else(|_| console::ADDR.into());
    let mut console = console::bind_or_off(&console_addr);
    // Headless, the console is the only way in: without it, fail at once.
    if headless && console.is_none() {
        std::process::exit(1);
    }
    let mut hands = chimera_core::console::Hands::new();
    let mut ed = chimera_core::console::EdState::new();

    while display.is_open() {
        // Before the frame's input and draw: the snapshot point the chip uses.
        let served = console.as_mut().map_or(Served::Idle, |c| {
            c.service(&mut DeskUnit {
                ui: &ui,
                frame: display.frame(),
                hands: Some(&mut hands),
                ed: Some(&mut ed),
                files: Some(&mut store),
            })
        });
        let now = Instant::now();
        let frame_us = now.duration_since(frame_start).as_micros() as u32;
        frame_start = now;

        let keys = display.get_keys();
        let at = Ms(first_light.elapsed().as_millis() as u32);
        controls.update_events_with(&keys, &hands.step(at), at);

        // Octave shift: [ and ]
        if keys.contains(&minifb::Key::LeftBracket) {
            octave = (octave - 1).max(-2);
        }
        if keys.contains(&minifb::Key::RightBracket) {
            octave = (octave + 1).min(2);
        }

        // Solo a DAC pair: F1-F3; F4 hears all three.
        for (key, pair) in [
            (minifb::Key::F1, 1),
            (minifb::Key::F2, 2),
            (minifb::Key::F3, 3),
            (minifb::Key::F4, 0),
        ] {
            if keys.contains(&key) {
                audio.solo(pair);
            }
        }

        // Piano keys play the selected Part's channel.
        let note = piano_note(&keys)
            .and_then(|n| MidiNote::new((n as i8 + octave * 12).clamp(0, 127) as u8));
        if note != current_note.map(|(_, n)| n) {
            if let Some((ch, n)) = current_note {
                audio.note_off(ch, n);
            }
            current_note = note.map(|n| (ui.project().part(ui.active_part).mix.channel, n));
            if let Some((ch, n)) = current_note {
                audio.note_on(ch, n, Velocity::DEFAULT);
            }
        }

        // ORBIT's latest view: the pages draw it, the drift is absorbed.
        ui.set_orbit_view(orbit_r.read());
        // The OP pages' band: the edited Part's newest voice.
        ui.set_formant_views(formant_r.read());
        // UI framework handles navigation + encoder -> param binding
        ui.handle_input(&controls);
        // The console's `ed`: sets as knob turns, then `ed part`, after the
        // hand's keys so a B*n* and `ed part n` in one frame land once.
        chimera_core::bank2::ed_apply(&mut ed, &mut ui);
        // Mapped CCs, in the room the hand's moves left.
        #[cfg(feature = "midi")]
        ui.hear_ccs(
            audio::MIDI_CTRL.drain(),
            chimera_hal::Controls::now_ms(&controls),
            audio.taken(),
        );
        // DIN OUT's pass: `--midi-out`'s thread sends it.
        #[cfg(feature = "midi")]
        ui.send_out(&audio::MIDI_OUT);
        if ui
            .take_dfu_synced(
                chimera_core::errand::Errand::HOST,
                &mut sync,
                &mut card,
                &mut store,
                &mut settings,
            )
            .is_some()
        {
            eprintln!("dfu: not in this build");
        }
        // Card work the keys asked for, under BUSY; a load publishes
        // once the audio acks, or the timeout passes.
        let busy = ui.card_pending();
        if busy {
            let (y0, y1) = draw_busy(&mut display);
            display.flush_region(y0, y1);
        }
        let cx = CardCx {
            card: &mut card,
            store: &mut store,
            sync: &mut sync,
            settings: &mut settings,
        };
        ui.card_work(
            chimera_core::errand::Errand::HOST,
            cx,
            &LOAD_LINK,
            |swap, u| {
                let deadline = Instant::now() + Duration::from_millis(LOAD_ACK_TIMEOUT_MS.into());
                let _ = swap.settle(&LOAD_LINK, || Instant::now() < deadline);
                audio.update(u.project(), LOAD_LINK.epoch(), |b| {
                    u.publish_orbit(&mut b.orbit);
                    u.publish_ui(b);
                });
            },
        );
        // Leaving SETTINGS syncs SYSTEM; a toast says how it went.
        ui.sync_system(
            chimera_core::errand::Errand::HOST,
            &mut sync,
            &mut card,
            &mut store,
            &mut settings,
        );
        display.set_theme(&ui.theme());
        if let Some(t) = pacer.due(Ms(first_light.elapsed().as_millis() as u32)) {
            ui.update(t);
        }

        // Push every Part, the FX and ORBIT to the audio thread.
        audio.update(ui.project(), LOAD_LINK.epoch(), |b| {
            ui.publish_orbit(&mut b.orbit);
            ui.publish_ui(b);
        });
        // The pads struck since: lit, and the shown Part's selected.
        audio.take_hits(&mut ui);

        ui.render_with_scope(&mut display, &perf.stats, scope_r.read());
        let now = Instant::now();
        let toast_ms = now.duration_since(toast_at).as_millis() as u32;
        toast_at = now;
        ui.step_idle(toast_ms, busy);
        if let ToastStep::Show(text) = ui.step_toast(toast_ms) {
            draw_toast(&mut display, text.as_str());
        }

        // An answer's time is the console's, not a frame spike.
        if served == Served::Idle {
            perf.record(frame_us, 0);
        }

        display.flush();
        // Headless, a request wakes the next lap at once; idle, it waits as a window would.
        match console.as_mut().filter(|_| headless) {
            Some(c) if served == Served::Idle => c.wait(LAP),
            Some(_) => {}
            None => std::thread::sleep(LAP),
        }
    }
}

/// Map held keyboard keys to MIDI note numbers (piano layout).
fn piano_note(keys: &[minifb::Key]) -> Option<u8> {
    let mappings: &[(minifb::Key, u8)] = &[
        (minifb::Key::Z, 60),
        (minifb::Key::S, 61),
        (minifb::Key::X, 62),
        (minifb::Key::D, 63),
        (minifb::Key::C, 64),
        (minifb::Key::V, 65),
        (minifb::Key::G, 66),
        (minifb::Key::B, 67),
        (minifb::Key::H, 68),
        (minifb::Key::N, 69),
    ];
    for &(key, note) in mappings {
        if keys.contains(&key) {
            return Some(note);
        }
    }
    None
}

/// The source gate's clock (ADR 0087): ms since the first call.
fn gate_ms() -> u32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u32
}

/// The pool arena: the chip's AXI static, here a leaked box, read by
/// `table`: `SOURCE_TABLE` where the audio runs.
fn leaked_arena(table: &'static SourceTable) -> ArenaWriter {
    ArenaWriter::new(Box::leak(vec![0; ARENA_BYTES].into_boxed_slice()), table)
}

/// The Parts' kits: the chip's ITCM static, here a leaked box.
fn leaked_kits() -> &'static mut chimera_core::project::Kits {
    Box::leak(Box::new(chimera_core::project::Kits::DEFAULT))
}
