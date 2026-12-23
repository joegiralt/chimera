// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Live output the goldens draw: two periods of a lopsided triangle, peak 0.5.
pub fn scope_fixture() -> [f32; SCOPE_LEN] {
    core::array::from_fn(|i| {
        let p = (i as f32 / 120.0) % 1.0;
        let s = 0.7;
        0.5 * if p < s {
            -1.0 + 2.0 * p / s
        } else {
            1.0 - 2.0 * (p - s) / (1.0 - s)
        }
    })
}

/// `f` of a bar as a clock phase.
pub fn phase(f: f64) -> chimera_core::orbit::clock::Phase {
    chimera_core::orbit::clock::Phase::new((f * 4_294_967_296.0) as u32)
}

/// The runner's view of the init scene at `f` of the first bar, playing:
/// what the ORBIT goldens draw from.
pub fn orbit_view(f: f64) -> chimera_core::orbit::runner::OrbitView {
    use chimera_core::orbit::clock::step_at;
    let mut v = chimera_core::orbit::runner::OrbitView {
        running: true,
        ..Default::default()
    };
    v.pos.phase = phase(f);
    for r in &mut v.rings {
        r.step = step_at(v.pos.phase, r.hits.steps());
    }
    v
}

/// WALK armed on CHRD's segment and `notes` captured into it: the
/// runner's `count`th capture, a third into the bar.
pub fn played(ui: &mut UiState, count: u8, notes: &[u8]) {
    use chimera_core::orbit::runner::{Capture, Captured};
    feed(ui, Input::turn(EncoderId::C, 1));
    let Capture::Segment(seg) = ui.orbit().capture else {
        panic!("PLAY arms the segment");
    };
    // Every command applied: the runner armed, nothing taken yet.
    let mut v = orbit_view(0.3);
    v.acked = ui.orbit().log().head();
    v.armed = Capture::Segment(seg);
    v.captured.count = ui.orbit().took;
    ui.set_orbit_view(&v);
    assert_eq!(ui.orbit().capture, Capture::Segment(seg), "armed");
    // Then the capture, and the runner disarmed by its take.
    v.armed = Capture::Off;
    let mut c = Captured {
        count,
        target: Capture::Segment(seg),
        scene: ui.project().orbit().current(),
        notes: [chimera_theory::Note::MIN; 8],
        len: notes.len() as u8,
    };
    for (n, &k) in c.notes.iter_mut().zip(notes) {
        *n = chimera_theory::Note::new(k).unwrap();
    }
    v.captured = c;
    ui.set_orbit_view(&v);
    assert_eq!(ui.orbit().took, count, "taken");
    assert_eq!(ui.orbit().capture, Capture::Off, "disarmed");
}

/// `orbit_view(f)` with ring 1 just fired: what ORB's golden draws.
pub fn orb_view(f: f64) -> chimera_core::orbit::runner::OrbitView {
    let mut v = orbit_view(f);
    v.rings[0].fired = 1;
    v
}

/// `orb_view(f)` with a MIDI clock leading at 133 BPM.
pub fn midi_view(f: f64) -> chimera_core::orbit::runner::OrbitView {
    use chimera_core::orbit::clock::{Bpm, ClockSource};
    chimera_core::orbit::runner::OrbitView {
        source: ClockSource::Midi,
        bpm: Bpm::new(133).unwrap(),
        ..orb_view(f)
    }
}

/// Part `p` on INIT Algo, where NEW has a factory Sound: for the tests
/// whose subject is an INIT Part, not NEW's.
pub fn init_part(ui: &mut UiState, p: PartId) {
    init_part_engine(ui, p, EngineType::Algo);
}

/// Part `p` on INIT `engine`.
pub fn init_part_engine(ui: &mut UiState, p: PartId, engine: EngineType) {
    let src = PartSource {
        part: p,
        from: PartFrom::Init(engine),
    };
    let c = ReplaceGuard::check(ui.project(), ui.template(), src).expect("a Clean Part");
    ui.project_mut().replace_part(c).expect("INIT loads");
}

/// `note` held on Part 1's channel for `blocks` blocks through a real
/// `Instrument` on the UI's Performance, and the voices' formant views
/// handed to the UI, as the shells do each frame.
pub fn hold_note(ui: &mut UiState, note: u8, blocks: usize) {
    use chimera_core::dsp::fx_bus::FxBus;
    use chimera_core::instrument::DacBlocks;
    use chimera_core::note_queue::{NoteEvent, NoteKind};
    use chimera_core::scope::{ScopeWriter, scope_buffer};
    let shared = Box::new(AudioShared::from_performance(ui.project().perf()));
    let mut inst = Box::new(Instrument::new(
        chimera_hal::SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
    let mut scope = ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0);
    inst.handle(
        NoteEvent {
            channel: ui.project().part(PartId::ALL[0]).mix.channel,
            note: chimera_core::MidiNote::new(note).unwrap(),
            kind: NoteKind::On(chimera_core::Velocity::new(100).unwrap()),
        },
        &shared,
    );
    for _ in 0..blocks {
        inst.render(&mut fx, &mut dac, &shared, &mut scope);
    }
    ui.set_formant_views(&inst.formant_views());
}

/// Hold SEQ into ORBIT, then B`n`'s tap: RING `n`'s RHYTHM.
pub fn to_ring(ui: &mut UiState, n: usize) {
    hold(ui, ButtonId::Seq);
    tap(ui, PART_KEYS[n - 1]);
}

const PART_KEYS: [ButtonId; 5] = [
    ButtonId::B1,
    ButtonId::B2,
    ButtonId::B3,
    ButtonId::B4,
    ButtonId::B5,
];

/// Load `engine`'s init Sound into Part 1 through the sound browser (EDIT + B1,
/// scroll to the init row, EDIT), then MINUS from the engine's home to its
/// first node.
pub fn load_init(ui: &mut UiState, engine: EngineType) {
    feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
    match INIT_TYPES.iter().position(|&c| c == engine) {
        Some(row) => {
            feed(ui, Input::turn(EncoderId::A, row as i8 - HEAD as i8));
            feed(ui, Input::press(ButtonId::Edit));
        }
        // TAPE: coming soon, so not listed (ADR 0132).
        None => ui.load_for_test(chimera_core::project::PartSource {
            part: chimera_core::project::PartId::ALL[0],
            from: chimera_core::project::PartFrom::Init(engine),
        }),
    }
    let home = chimera_core::ui::nav::chain_def_for(engine).home();
    assert_eq!(
        ui.location(),
        chimera_core::ui::nav::Location::pages(chimera_core::project::PartId::ALL[0], home),
        "a load lands on the engine's home"
    );
    for _ in 0..home.node() {
        feed(ui, Input::press(ButtonId::Minus));
    }
}

/// TAPE's init on Part 1, at DECK, MODEL turned from LOOP to `m`.
pub fn tape_deck(ui: &mut UiState, m: Way) {
    load_init(ui, EngineType::Tape);
    plus(ui, 1); // SRC · DECK
    to_machine(ui, m);
}

/// MODEL turned from WALK in LOOP, the neutral, to `m`'s machine; on WALK
/// DIRECTION (cell 4) turned to `m`'s, and TRON switched on.
fn to_machine(ui: &mut UiState, m: Way) {
    let (machine, d, tron) = m.parts();
    let by = machine.index() as i8 - TapeMachine::Walk.index() as i8;
    if by != 0 {
        feed(ui, Input::turn(EncoderId::A, by));
    }
    let by = d as i8 - Direction::Loop as i8;
    if machine == TapeMachine::Walk && by != 0 {
        feed(ui, Input::turn(EncoderId::D, by));
    }
    if tron == chimera_core::dsp::tape_engine::Tron::On {
        // TRON is the WALK page's: set it, as its toggle would.
        let p = chimera_core::project::PartId::ALL[0];
        ui.project_mut()
            .edit_part(p)
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound")
            .tron = tron;
        feed(ui, Input::default());
    }
}

/// Samples as the arena holds them: a descriptor, then 12 bits each.
pub(super) fn held(shape: Shape, count: u8, rate: u16, x: &[f32]) -> Vec<u8> {
    let d = Descriptor::whole(shape, count, rate).expect("a descriptor");
    let s: Vec<i16> = x
        .iter()
        .map(|&v| (chimera_core::dsp::clampf(v, -1.0, 1.0) * 2047.0).round() as i16)
        .collect();
    let mut h = d.to_bytes().to_vec();
    h.resize(DESC_LEN + 3 * s.len().div_ceil(2), 0);
    pack12(&s, &mut h[DESC_LEN..]);
    h
}

/// The strip's source, held in the pool and on Part 1's Sound: two
/// plucks, 1.5 s at 24 kHz; or (`wave`) a transwave of 8 frames, each
/// louder than the last.
pub fn strip_source(ui: &mut UiState, wave: bool) {
    let (shape, count, rate, x): (_, _, u16, Vec<f32>) = if wave {
        let len = frame_len(512) as usize;
        let x = (0..8 * len)
            .map(|i| {
                (0.3 + 0.1 * (i / len) as f32) * (i as f32 * core::f32::consts::FRAC_PI_4).sin()
            })
            .collect();
        (Shape::Transwave, 8, 48_000, x)
    } else {
        let x = (0..36_000)
            .map(|i| {
                let t = i as f32 / 24_000.0;
                let env = (-5.0 * t).exp()
                    + if t < 0.75 {
                        0.0
                    } else {
                        0.8 * (-5.0 * (t - 0.75)).exp()
                    };
                0.95 * env * (core::f32::consts::TAU * 180.0 * t).sin()
            })
            .collect();
        (Shape::Plain, 1, 24_000, x)
    };
    let r = SourceRef {
        crc: 0x5791_0001 + u32::from(wave),
        frames: x.len() as u32,
        rate,
    };
    let held = held(shape, count, rate, &x);
    ui.project_mut().source_store(r, &held).unwrap();
    ui.project_mut().edit_part(PartId::ALL[0]).sound.source = Some(TapeSource { r, tune: None });
}

/// What SOURCE's card goldens do once SOURCE is on the CHOIR's row.
#[derive(Clone, Copy, PartialEq)]
pub enum CardRow {
    /// Shown: its name, the hint, the meter's preview.
    On,
    /// The pool filled first: WON'T FIT in ALERT.
    Full,
    /// MIX + PLUS, every pass: the Part plays it, named.
    Loaded,
    /// MIX + PLUS, then the card gone: CARD READ FAILED.
    Failed,
}

/// TAPE's init on Part 1 at SRC, the CHOIR (1.2 s at 24 kHz, 41K) on the
/// card, and SOURCE turned onto its row; then `then`.
pub fn src_card(ui: &mut UiState, then: CardRow) {
    use chimera_core::name::SoundName;
    use chimera_core::storage::{SourceHead, WholeShape, source_crc, write_source};
    load_init(ui, EngineType::Tape);
    let x: Vec<f32> = (0..27_648)
        .map(|i| {
            let t = i as f32 / 24_000.0;
            let swell = (core::f32::consts::PI * t / 1.152).sin();
            0.8 * swell * (core::f32::consts::TAU * 220.0 * t).sin()
        })
        .collect();
    let h = held(Shape::Plain, 1, 24_000, &x);
    let data = &h[DESC_LEN..];
    let head = SourceHead {
        sref: SourceRef {
            crc: source_crc(WholeShape::Plain, 1, data),
            frames: x.len() as u32,
            rate: 24_000,
        },
        shape: Shape::Plain,
        count: 1,
        root: 5_700,
        period_q16: 109 << 16,
        name: SoundName::new("CHOIR").unwrap(),
    };
    let mut s = MemStore::new(1);
    let w = Card::new().run(&mut s, |s, r| write_source(s, r, &head, data));
    w.unwrap().result.unwrap();
    if then == CardRow::Full {
        // PING takes its source whole: a row too big won't stream instead
        // (slice 1 § 5.6).
        let p1 = chimera_core::project::PartId::ALL[0];
        let t = ui
            .project_mut()
            .edit_part(p1)
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound");
        t.set_way(chimera_core::dsp::tape_engine::Way::Ping);
        strip_source(ui, false);
        strip_source(ui, true);
        let mut crc = 0x0F11_0000;
        while ui.project().pool().free().bytes() > 40_000 {
            let r = SourceRef {
                crc,
                frames: 20_000,
                rate: 24_000,
            };
            let x = vec![0.0; 20_000];
            ui.project_mut()
                .source_store(r, &held(Shape::Plain, 1, 24_000, &x))
                .unwrap();
            crc += 1;
        }
    }
    let mut r = Rig::new(ui, s);
    r.feed(Input::turn(EncoderId::A, 100)); // the card's row, the last
    r.work(); // its head
    match then {
        CardRow::On | CardRow::Full => {}
        CardRow::Loaded => {
            feed(r.ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
            while r.ui.card_pending() {
                r.work();
            }
        }
        CardRow::Failed => {
            feed(r.ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
            r.work();
            r.s.eject();
            r.work();
        }
    }
}

/// Part 1's WALK in `mode`, its FADE the MODE edit's default.
pub fn play_mode(ui: &mut UiState, mode: Direction) {
    let p = chimera_core::project::PartId::ALL[0];
    let t = ui
        .project_mut()
        .edit_part(p)
        .sound
        .params
        .tape_mut()
        .expect("a TAPE Sound");
    (t.machine, t.direction, t.drag) = (TapeMachine::Walk, mode, fade_default(mode));
}

/// TAPE's init on Part 1 with the strip's source, at DECK, MODEL turned
/// to `m`, the audio's heads `heads`.
pub fn tape_strip(ui: &mut UiState, m: Way, heads: Heads) {
    load_init(ui, EngineType::Tape);
    strip_source(ui, m == Way::Wave);
    plus(ui, 1); // SRC · DECK
    to_machine(ui, m);
    let from: &'static PartHeads = Box::leak(Box::new(PartHeads::new()));
    from.publish(0, heads);
    ui.hear_heads(from);
}

/// The OSC node's index on the Algo chain.
pub fn osc_node() -> usize {
    use chimera_core::ui::block_registry::{ALGO_CHAIN, ALGO_WAVE};
    ALGO_CHAIN
        .blocks
        .iter()
        .position(|b| b.def.id == ALGO_WAVE.id)
        .expect("OSC is on the Algo chain")
}

/// From Part 1's home (ALGO), PLUS to the OSC node.
pub fn to_osc(ui: &mut UiState) {
    plus(ui, osc_node());
}

/// From Part 1's home, to OSC, then EDIT down to the LEVEL sub-page.
pub fn to_level_page(ui: &mut UiState) {
    to_osc(ui);
    to_osc_sub(ui, &chimera_core::ui::block_registry::ALGO_LEVEL);
}

/// From OSC or an earlier OSC sub-page, EDIT on down to `def`.
pub fn to_osc_sub(ui: &mut UiState, def: &chimera_core::ui::block_def::BlockDef) {
    use chimera_core::ui::block_registry::ALGO_CHAIN;
    let subs = ALGO_CHAIN.blocks[osc_node()].sub_pages;
    let n = subs.iter().position(|d| d.id == def.id).map_or_else(
        || {
            assert_eq!(def.id, chimera_core::ui::block_registry::ALGO_FORMANT.id);
            1
        },
        |i| i + 1,
    );
    while ui.page_def().id != def.id {
        let before = ui.page_def().id;
        feed(ui, Input::press(ButtonId::Edit));
        assert_ne!(
            before,
            ui.page_def().id,
            "EDIT moves on toward sub-page {n}"
        );
    }
}

/// From Part 1's first node, on to the engine's node and EDIT down its
/// sub-list to PIT.
pub fn to_pitch(ui: &mut UiState, engine: EngineType) {
    use chimera_core::ui::block_registry::{
        ALGO_CHAIN, MODAL_PLUCK_CHAIN, PITCH, TAPE_CHAIN, VA_CHAIN,
    };
    let chain = match engine {
        EngineType::Algo => &ALGO_CHAIN,
        EngineType::Modal => &MODAL_PLUCK_CHAIN,
        EngineType::Tape => &TAPE_CHAIN,
        EngineType::Va => &VA_CHAIN,
        EngineType::Drum => panic!("DRUM has no PIT page"),
        EngineType::Prism => panic!("PRISM has no PIT page yet (its TONES pages, PRISM Task 7)"),
    };
    let node = chain.engine_node();
    plus(ui, node);
    let n = chain.blocks[node]
        .sub_pages
        .iter()
        .position(|d| d.id == PITCH.id)
        .unwrap()
        + 1;
    for _ in 0..n {
        feed(ui, Input::press(ButtonId::Edit));
    }
    assert_eq!(
        ui.page(),
        chimera_core::ui::page::PageKey::Part {
            def: PITCH.id,
            op: chimera_core::addr::Op::A
        },
        "{engine:?}"
    );
}

pub fn plus(ui: &mut UiState, n: usize) {
    for _ in 0..n {
        feed(ui, Input::press(ButtonId::Plus));
    }
}

/// At the MOD node: its home is the matrix.
pub(super) fn to_matrix(ui: &mut UiState) {
    assert_eq!(
        ui.page(),
        chimera_core::ui::page::PageKey::Part {
            def: chimera_core::ui::block_registry::MOD_MATRIX.id,
            op: chimera_core::addr::Op::A
        }
    );
}

/// From Part 1's home to the MOD node (MTX), then EDIT ×`n` down its sub-list
/// to `def`.
pub fn to_mod_sub(ui: &mut UiState, n: usize, def: &chimera_core::ui::block_def::BlockDef) {
    plus(ui, 4);
    for _ in 0..n {
        feed(ui, Input::press(ButtonId::Edit));
    }
    assert_eq!(
        ui.page(),
        chimera_core::ui::page::PageKey::Part {
            def: def.id,
            op: chimera_core::addr::Op::A
        },
        "{}",
        def.name
    );
}

/// From Part 1's home to E3: type B, ENV · AD by default.
pub(super) fn to_e3(ui: &mut UiState) {
    to_mod_sub(ui, 3, &reg::ENV_3);
}

/// ENV1→CUTOFF +20, ENV1→FX −30, LFO1→CUTOFF +42 (selected).
/// FREQ (CUTOFF) and FX are permanent columns, 0 and 3: no priming.
pub(super) fn mod_matrix(ui: &mut UiState) {
    plus(ui, 4);
    to_matrix(ui);
    feed(ui, Input::turn(EncoderId::E, 20)); // ENV → FREQ
    feed(ui, Input::turn(EncoderId::B, 3));
    feed(ui, Input::turn(EncoderId::E, -30)); // ENV → FX
    feed(ui, Input::turn(EncoderId::A, 3)); // LFO1
    feed(ui, Input::turn(EncoderId::B, -3));
    feed(ui, Input::turn(EncoderId::E, 42)); // LFO → FREQ, selected
}

/// Prime the focused slot for modulation (MIX + PLUS).
pub(super) fn prime(ui: &mut UiState) {
    feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
}

/// Part 1 on INIT Algo as filter `kind`, on FLT (or FLT › MOD with `sub`).
/// LFO 1 at 3 Hz, full depth, into FREQ at +64.
pub fn lfo_on_freq(ui: &mut UiState) {
    let l = &mut ui.params_mut().lfos[0];
    (l.depth, l.rate) = (1.0, 3.0);
    ui.mod_state_mut().set_fixed(
        chimera_core::modulation::ModSource::Lfo1.index(),
        chimera_core::modulation::FixedCol::Freq,
        64,
    );
}

pub fn on_flt(ui: &mut UiState, kind: chimera_core::dsp::filter::FilterKind, sub: bool) {
    init_part(ui, PartId::ALL[0]);
    ui.params_mut().filter.set_kind(kind);
    plus(ui, 2);
    if sub {
        feed(ui, Input::press(ButtonId::Edit)); // FLT › MOD
    }
}

/// Part 1 on INIT Algo as filter `kind` with FX `fx`, on FLT › FX.
pub fn on_flt_fx(
    ui: &mut UiState,
    kind: chimera_core::dsp::filter::FilterKind,
    fx: chimera_core::dsp::voice_fx::params::FxType,
) {
    on_flt(ui, kind, true);
    ui.params_mut().fx.set_type(fx);
    feed(ui, Input::press(ButtonId::Edit)); // FLT › FX
}

/// The LED cases: the clip each shows, taken after the lerps settle
/// (`UiState::show_clip`, the meter's read with no time passed).
pub const LEDS: &[(&str, f32)] = &[
    ("flt_led_0", 0.0),
    ("flt_led_half", 0.5),
    ("flt_led_full", 1.0),
];

/// From Part 1's home to the MOD node on `engine`'s chain (its matrix).
pub(super) fn to_matrix_on(ui: &mut UiState, engine: EngineType) {
    let node = chimera_core::ui::nav::chain_def_for(engine)
        .blocks
        .iter()
        .position(|b| b.def.id == reg::MOD_MATRIX.id)
        .expect("MOD on every Part chain");
    plus(ui, node);
    to_matrix(ui);
}
