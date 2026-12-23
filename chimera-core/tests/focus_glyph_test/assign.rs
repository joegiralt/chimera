// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const SWITCH: FocusGlyph = FocusGlyph::Switch;
const LFO: FocusGlyph = FocusGlyph::Lfo;
const LEVEL: FocusGlyph = FocusGlyph::LevelBar;
const XF: FocusGlyph = FocusGlyph::Crossfader;
const BRAID: FocusGlyph = FocusGlyph::Composite(CompositeId::ChorusBraid);
const TAPE: FocusGlyph = FocusGlyph::Tape;

/// Params assigned a glyph other than ARC, by `(block kind, ident)`: every
/// instance of the block (`AlgoOp`, `Env`, `Lfo`) alike. Assigning a glyph
/// adds its rows here.
const ASSIGNED: &[(&str, &str, FocusGlyph)] = &[
    // Word choices: the word is the value, there is no amount to gauge.
    ("Modal", "MODE", NONE),
    ("Va", "MODE", FocusGlyph::Va(VaGlyph::Mode)),
    ("Va", "NOISEKIND", NONE),
    ("Va", "WAVE1", FocusGlyph::Va(VaGlyph::Wave(VaOsc::One))),
    ("Va", "WAVE2", FocusGlyph::Va(VaGlyph::Wave(VaOsc::Two))),
    // SHAPE draws the wave it makes (private #980).
    ("Va", "SHAPE1", FocusGlyph::Va(VaGlyph::Wave(VaOsc::One))),
    ("Va", "SHAPE2", FocusGlyph::Va(VaGlyph::Wave(VaOsc::Two))),
    // TAPE's machine cells: the machine's glyph (ADR 0173).
    ("TapeEngine", "MODEL", TAPE),
    ("TapeEngine", "TYPE", TAPE),
    ("TapeEngine", "SLICE", NONE),
    ("TapeEngine", "WOW", TAPE),
    // WALK's DIRECTION lays the footsteps; TRON is a toggle; DRIFT
    // scatters them (ADR 0203).
    ("TapeEngine", "MODE", TAPE),
    ("TapeEngine", "TRON", SWITCH),
    ("TapeEngine", "DRIFT", TAPE),
    ("TapeEngine", "RETRIG", NONE),
    ("TapeEngine", "KEY", TAPE),
    ("TapeEngine", "POSITION", TAPE),
    ("TapeEngine", "MOTION", TAPE),
    ("TapeEngine", "TAPE", TAPE),
    ("TapeEngine", "AGE", TAPE),
    ("TapeEngine", "SIZE", TAPE),
    ("TapeEngine", "XFADE", TAPE),
    ("TapeEngine", "DRAG", TAPE),
    ("TapeEngine", "STRETCH_LENGTH", TAPE),
    ("TapeEngine", "GRAIN", TAPE),
    ("TapeEngine", "SPRAY", TAPE),
    ("TapeEngine", "STRETCH_END", TAPE),
    ("Algo", "ALG_A", NONE),
    ("Algo", "ALG_B", NONE),
    ("Filter", "KIND", NONE),
    ("Filter", "MODE", NONE),
    ("Filter", "VOICE", NONE),
    ("VoiceFx", "TYPE", NONE),
    // PRE and POST: its own glyph comes with FLT › FX.
    ("VoiceFx", "PLACE", NONE),
    // The jacks: a source's name, no amount (that is FM3's and QM's).
    ("Filter", "FM3IN", NONE),
    ("Filter", "QMIN", NONE),
    ("Env", "TYPE", NONE),
    ("Env", "SPEED", NONE),
    ("Env", "HOLD", NONE),
    ("Env", "MODE", NONE),
    ("Env", "FORM", NONE),
    ("Env", "ENV_FORM", NONE),
    ("Env", "LFO_FORM", NONE),
    ("Env", "BRST_FORM", NONE),
    ("Lfo", "TYPE", NONE),
    ("Lfo", "FORM", LFO),
    ("Lfo", "SHAPE", LFO),
    // A wave choice: a scope tracing its table.
    ("AlgoOp", "WAVE", FocusGlyph::Wave),
    // SKIRT is a window's step, VSLOT a vowel slot: words and digits, no amount.
    ("AlgoOp", "SKIRT", NONE),
    ("AlgoOp", "VSLOT", NONE),
    // Semitones: a note on the staff.
    ("Algo", "TRNSP", FocusGlyph::Staff),
    // Two states, one of them off: a toggle.
    ("Lfo", "SYNC", LFO),
    // The LFO page's own glyphs (ADR 0177): every control but TYPE.
    ("Lfo", "RATE", LFO),
    ("Lfo", "PHASE", LFO),
    ("Lfo", "DEPTH", LFO),
    ("Lfo", "RISE", LFO),
    ("Lfo", "FALL", LFO),
    ("Lfo", "SHAPE_B", LFO),
    // Set-and-leave levels, 0 to max: a fader.
    ("Out", "LEVEL", LEVEL),
    ("AlgoOp", "LEVEL", LEVEL),
    ("AlgoOp", "FDBK", LEVEL),
    ("Part", "LEVEL", LEVEL),
    ("Out", "SEND1", LEVEL),
    ("Out", "SEND2", LEVEL),
    ("Out", "SEND3", LEVEL),
    ("Tape", "MIX", LEVEL),
    ("Va", "AMOUNT", FocusGlyph::Va(VaGlyph::Blend)),
    ("Va", "SUB", LEVEL),
    ("Va", "NOISE", LEVEL),
    // STABILITY's spirit level (private #593), VA's and the filter's.
    ("Va", "STAB", FocusGlyph::Stability),
    ("Filter", "STAB", FocusGlyph::Stability),
    ("Filter", "FB", FocusGlyph::Feedback),
    ("Comp", "MAKEUP", LEVEL),
    ("Comp", "MIX", LEVEL),
    ("Comp", "VOL", LEVEL),
    // The chorus, all four params: the braid.
    ("Chorus", "MODE", BRAID),
    ("Chorus", "RATE", BRAID),
    ("Chorus", "DEPTH", BRAID),
    ("Chorus", "MIX", BRAID),
    // The delay, all seven params, CHAR's included: the rings.
    ("Delay", "TIME", RINGS),
    ("Delay", "FDBK", RINGS),
    ("Delay", "WOW", RINGS),
    ("Delay", "SAT", RINGS),
    ("Delay", "TONE", RINGS),
    ("Delay", "MIX", RINGS),
    ("Delay", "REV", RINGS),
    // TAPE and GRAIN: two delays, a word (ADR 0202). GRAIN's four pots
    // keep the arc: the rings draw TAPE's head.
    ("Delay", "TYPE", NONE),
    // FREE and SYNC: a word. Its note keeps the arc, a place in the list
    // (ADR 0302).
    ("Delay", "SYNC", NONE),
    // The reverb: every knob shows its composite (the cube under QUAD);
    // TYPE and SYNC are words (reverb TYPEs spec § TYPE and the words).
    ("Reverb", "TIME", CUBE),
    ("Reverb", "DAMP", CUBE),
    ("Reverb", "SIZE", CUBE),
    ("Reverb", "MIX", CUBE),
    ("Reverb", "TONE", CUBE),
    ("Reverb", "DIFFUSE", CUBE),
    ("Reverb", "PREDELAY", CUBE),
    ("Reverb", "SHAPE", CUBE),
    ("Reverb", "SMEAR", CUBE),
    ("Reverb", "RATE", CUBE),
    ("Reverb", "DENSITY", CUBE),
    ("Reverb", "TYPE", NONE),
    ("Reverb", "SYNC", NONE),
    // The return's SMART EQ role (ADR 0296): three words.
    ("Reverb", "ROLE", NONE),
    // Blends between two ends: a crossfader.
    ("Algo", "MORPH", XF),
    ("VoiceFx", "MIX", XF),
    ("Pitch", "STEAL", NONE),
    ("Pitch", "SNAP", NONE),
    ("Part", "MODE", NONE),
    ("Part", "OUT", NONE),
    ("Part", "SNAP", NONE),
    ("Part", "HELD", NONE),
    ("Part", "TUNING", NONE),
    ("Part", "MAPPING", NONE),
    // AUTO, then counts: a list, no arc (ADR 0281).
    ("Part", "MAX_VOICES", NONE),
    ("Part", "RESERVE", NONE),
    // A toggle (ADR 0284).
    ("Part", "LO_CUT", SWITCH),
    // SMART EQ (ADR 0296): a toggle, and three named roles.
    ("Comp", "SMART_EQ", SWITCH),
    ("Comp", "AMOUNT", LEVEL),
    // KEY (ADR 0303): sources, not a scale.
    ("Comp", "KEY", NONE),
    ("Part", "ROLE", NONE),
    ("Theme", "GAMMA", NONE),
    ("Theme", "ACCENT", NONE),
    ("Theme", "HINTS", SWITCH),
    ("Theme", "INVERT", SWITCH),
    ("Theme", "SAVER", NONE),
    ("Theme", "PAGES", NONE),
    ("Theme", "TEXT", NONE),
    ("Theme", "FOLLOW", NONE),
    ("Theme", "ALGO_FIRST", NONE),
    ("Theme", "CAMERA", NONE),
    ("Midi", "SYNC", NONE),
    ("Midi", "PUSH", SWITCH),
    ("Midi", "ECHO", SWITCH),
    ("Midi", "PRGIN", SWITCH),
    ("Midi", "PARAM_OUT", SWITCH),
    ("Midi", "BUILT_IN", SWITCH),
    ("OrbitChords", "KEY", NONE),
    ("OrbitChords", "SCALE", NONE),
    ("OrbitRing", "MUTE", SWITCH),
    ("OrbitRing", "SNAP", NONE),
    ("OrbitRing", "MODE", NONE),
    ("OrbitRing", "WALK", NONE),
    // PRISM's tones: the ALGO wave picture, word choices, switches.
    ("PrismTone", "T_ON", SWITCH),
    ("PrismTone", "T_WAVE", FocusGlyph::Wave),
    ("PrismTone", "T_LEVEL", LEVEL),
    ("PrismTone", "T_FMODE", NONE),
    ("PrismMod", "L1_SHAPE", NONE),
    ("PrismMod", "L1_KEYTRIG", SWITCH),
    ("PrismMod", "L2_SHAPE", NONE),
    ("PrismMod", "L2_KEYTRIG", SWITCH),
];

/// Named choices that keep the ARC: their names are numbers on a scale,
/// so the arc still says where in the range the value sits.
const NAMED_ARC: &[(&str, &str)] = &[
    ("AlgoOp", "CRSE"),
    ("Modal", "MODES"),
    ("Comp", "RATIO"),
    ("Theme", "BRIGHT"),
    ("Theme", "BLACK"),
    // 0 to 3 extra octaves.
    ("OrbitRing", "RANGE"),
    // OFF, then 1 to 15 member channels (ADR 0252).
    ("Midi", "MPE_LOWER"),
    ("Midi", "MPE_UPPER"),
    // OFF, then channels 1 to 16 (ADR 0254).
    ("Midi", "MIXER_CH"),
    ("Midi", "SEQ_CH"),
    ("Midi", "AUTO_CH"),
    // OFF, then -24 dB to 0 dB (ADR 0260).
    ("Midi", "USB_IN"),
];

/// Two-value choices that are two peers, not on and off: a toggle would
/// read one of them as "off". They show the word (NONE).
const TWO_PEERS: &[(&str, &str)] = &[
    // PARAMS and OPS: two orders of the same pages.
    ("Theme", "ALGO_FIRST"),
    // CLEAN and 2040: two filters (until DIRTY makes three).
    ("Filter", "KIND"),
    // REV2 and EXP: two circuits, neither off.
    ("Filter", "VOICE"),
    // PRE and POST: either side of the filter, neither off.
    ("VoiceFx", "PLACE"),
    // A and B are two envelope designs.
    ("Env", "TYPE"),
    // CLASSIC and FUNC are two LFO designs.
    ("Lfo", "TYPE"),
    // MONO and POLY: neither is off.
    ("Part", "MODE"),
    // ROW and STACK: two drawings of the map.
    ("Theme", "PAGES"),
    // NORMAL and LARGE: two sizes, neither off.
    ("Theme", "TEXT"),
    // CUT and GLIDE: two ways to steal; GLIDE could read as "glide on".
    ("Pitch", "STEAL"),
    // CHROMA and MUSICAL: two ladders for PITCH's steps.
    ("Pitch", "SNAP"),
    // CAPSTAN and WARBLE: two flutters.
    ("TapeEngine", "WOW"),
    // TAPE and GRAIN: two delays.
    ("Delay", "TYPE"),
    // FREE and SYNC: two ways to read TIME, neither is off.
    ("Delay", "SYNC"),
    // SCALE and CHORD: two sets to snap to.
    ("OrbitRing", "SNAP"),
    // STEP and POOL: two ways to pick a note.
    ("OrbitRing", "MODE"),
    // STAY and RE-SNAP: two ways to hold a key through a chord change.
    ("Part", "HELD"),
    ("Part", "MAPPING"),
    // INT and EXT: two clocks to follow, neither is off.
    ("Midi", "SYNC"),
    // MONO and POLY: two ways to splice a grain.
    ("TapeEngine", "TYPE"),
    // STACK and CUT: two ways a hit meets the last.
    ("TapeEngine", "RETRIG"),
    // POSITION and PITCH: two things a SCRUB key chooses.
    ("TapeEngine", "KEY"),
    // HOLD and STOP: two ends of a stretch, neither off.
    ("TapeEngine", "STRETCH_END"),
];

/// Every LEVEL BAR param is a unipolar level, 0 to max.
#[test]
fn level_bars_are_unipolar() {
    for b in BlockRef::ALL {
        for s in b.specs().iter().filter(|s| s.glyph == FocusGlyph::LevelBar) {
            assert!(!s.fmt.is_bipolar(), "{b:?}.{}: bipolar keeps ARC", s.ident);
            assert!(s.min == 0.0 && s.max > 0.0, "{b:?}.{}: 0 to max", s.ident);
        }
    }
}

/// Least gap between a SWITCH word and the pill.
const SWITCH_GAP: i32 = 6;

/// `Env` for `Env(Env1)`: the block's kind, every instance alike.
fn kind(b: BlockRef) -> String {
    format!("{b:?}").split('(').next().unwrap().to_string()
}

#[test]
fn every_param_is_arc_unless_assigned() {
    for b in BlockRef::ALL {
        for s in b.specs() {
            let want = ASSIGNED
                .iter()
                .find(|(k, id, _)| *k == kind(b) && *id == s.ident)
                .map_or(FocusGlyph::Arc, |a| a.2);
            assert_eq!(s.glyph, want, "{b:?}.{}", s.ident);
        }
    }
}

/// Every named choice is decided: NONE, or listed as keeping the arc.
#[test]
fn every_named_choice_is_decided() {
    for b in BlockRef::ALL {
        for s in b.specs() {
            if !matches!(s.fmt, ValFmt::Names(_)) {
                continue;
            }
            let id = (kind(b), s.ident);
            let none = ASSIGNED.iter().any(|a| (a.0, a.1) == (id.0.as_str(), id.1));
            let arc = NAMED_ARC
                .iter()
                .any(|a| (a.0, a.1) == (id.0.as_str(), id.1));
            assert!(none ^ arc, "{b:?}.{}: NONE or NAMED_ARC, once", s.ident);
        }
    }
}

/// Every two-value named choice is a toggle (SWITCH) or two peers (NONE).
#[test]
fn every_two_state_choice_is_decided() {
    for b in BlockRef::ALL {
        for s in b.specs() {
            let ValFmt::Names(names) = s.fmt else {
                continue;
            };
            // The LFO's two-state SYNC draws the LFO itself (ADR 0177).
            if names.len() != 2 || s.glyph == FocusGlyph::Lfo {
                continue;
            }
            let k = kind(b);
            let peers = TWO_PEERS
                .iter()
                .any(|p| (p.0, p.1) == (k.as_str(), s.ident));
            assert!(
                (s.glyph == FocusGlyph::Switch) ^ peers,
                "{b:?}.{}: SWITCH or TWO_PEERS, once",
                s.ident
            );
            // TAPE's two-word cells show the machine (ADR 0173).
            if peers {
                assert!(
                    matches!(s.glyph, FocusGlyph::None | FocusGlyph::Tape),
                    "{b:?}.{}",
                    s.ident
                );
            }
        }
    }
}

/// Every word of a SWITCH param fits before the pill at the focus size.
#[test]
fn every_switch_word_fits_beside_the_pill() {
    let room = theme::SWITCH_CX - theme::SWITCH_W / 2 - SWITCH_GAP - theme::FOCUS_VALUE_X;
    for b in BlockRef::ALL {
        for s in b.specs().iter().filter(|s| s.glyph == FocusGlyph::Switch) {
            let ValFmt::Names(names) = s.fmt else {
                panic!("{b:?}.{}: SWITCH on a value that isn't named", s.ident);
            };
            assert_eq!(names.len(), 2, "{b:?}.{}: two states", s.ident);
            for w in names {
                let width = draw::text_width(&theme::FONT_FOCUS, w, 0);
                assert!(width <= room, "{b:?}.{} {w}: {width} > {room}", s.ident);
            }
        }
    }
}

/// Values the spec names read as words everywhere, as their panels show
/// them; names are display only (disk codes are pinned elsewhere).
#[test]
fn chorus_mode_and_lfo_shape_and_sync_are_named() {
    use chimera_core::dsp::chorus::ChorusParams;
    let names = |b: BlockRef, id| match ParamAddr::new(b, id).spec().unwrap().fmt {
        ValFmt::Names(n) => n.to_vec(),
        f => panic!("{b:?}: {f:?}"),
    };
    assert_eq!(
        names(BlockRef::Chorus, ChorusParams::MODE),
        ["OFF", "I", "II", "I+II", "FLANGER", "PHASER"]
    );
    let lfo = BlockRef::Lfo(LfoSlot::Lfo1);
    assert_eq!(
        names(lfo, LfoParams::SHAPE),
        ["SINE", "TRI", "SAW", "SQR", "S&H"]
    );
    assert_eq!(names(lfo, LfoParams::SYNC), ["FREE", "RETRIG"]);
}

/// Every word of a NONE param fits the whole band at the focus size.
#[test]
fn every_none_word_fits_the_band() {
    let room = theme::SCREEN_W - theme::MARGIN_X - theme::FOCUS_VALUE_X;
    for b in BlockRef::ALL {
        for s in b.specs().iter().filter(|s| s.glyph == FocusGlyph::None) {
            let ValFmt::Names(names) = s.fmt else {
                // A small integer (SKIRT's 0–3) is a digit, which fits.
                assert!(
                    matches!(s.fmt, ValFmt::Int(n) if n < 10),
                    "{b:?}.{}: NONE on a value that isn't a word",
                    s.ident
                );
                continue;
            };
            for w in names {
                let width = draw::text_width(&theme::FONT_FOCUS, w, 0);
                assert!(width <= room, "{b:?}.{} {w}: {width} > {room}", s.ident);
            }
        }
    }
}

#[test]
fn glyph_is_hand_assigned_on_the_spec() {
    let s = ParamSpec::continuous(
        0,
        "X",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        0.1,
        false,
        Smoothing::KNOB,
    );
    assert_eq!(s.glyph, FocusGlyph::Arc);
    let s = s.glyph(FocusGlyph::Composite(CompositeId::Reverb));
    assert_eq!(s.glyph, FocusGlyph::Composite(CompositeId::Reverb));
    assert_eq!(FocusGlyph::default(), FocusGlyph::Arc);
}

#[test]
fn each_glyph_maps_to_its_gauge() {
    // STAFF reads semitones: `staff_eases_between_semitones`.
    for g in FocusGlyph::ALL
        .into_iter()
        .filter(|&g| g != FocusGlyph::Staff)
    {
        let want = match g {
            FocusGlyph::None => Gauge::None,
            FocusGlyph::Switch => Gauge::Switch { on: 0.25 },
            FocusGlyph::LevelBar => Gauge::LevelBar {
                value: 0.25,
                ticks: 8,
            },
            FocusGlyph::Crossfader => Gauge::Crossfader { value: 0.25 },
            // Index 31.75 of 127, past the last kind: clamped to NOISE.
            FocusGlyph::Wave => Gauge::Wave(OpKind::Noise),
            // A built composite: whatever its inputs make of it.
            FocusGlyph::Composite(CompositeId::ChorusBraid) => Gauge::Switch { on: 9.0 },
            FocusGlyph::Composite(CompositeId::DelayRings) => Gauge::Switch { on: 8.0 },
            FocusGlyph::Composite(CompositeId::Reverb) => Gauge::Switch { on: 7.0 },
            FocusGlyph::Va(VaGlyph::Wave(VaOsc::One)) => Gauge::Switch { on: 10.0 },
            FocusGlyph::Va(VaGlyph::Wave(VaOsc::Two)) => Gauge::Switch { on: 11.0 },
            FocusGlyph::Va(VaGlyph::Mode) => Gauge::Switch { on: 12.0 },
            FocusGlyph::Va(VaGlyph::Blend) => Gauge::Switch { on: 13.0 },
            FocusGlyph::Tape => Gauge::Switch { on: 14.0 },
            FocusGlyph::Lfo => Gauge::Switch { on: 15.0 },
            FocusGlyph::Drum => Gauge::Switch { on: 16.0 },
            // (1 − 0.25)² of the travel, the bubble at half of it.
            FocusGlyph::Stability => Gauge::Stability {
                offset: 6,
                reach: 12,
            },
            // -0.5 in eighths.
            FocusGlyph::Feedback => Gauge::Feedback { q: -4 },
            _ => Gauge::Arc {
                value: 0.25,
                bipolar: true,
            },
        };
        let composite = |reads| match reads {
            Reads::Composite(CompositeId::ChorusBraid) => Gauge::Switch { on: 9.0 },
            Reads::Composite(CompositeId::DelayRings) => Gauge::Switch { on: 8.0 },
            Reads::Composite(CompositeId::Reverb) => Gauge::Switch { on: 7.0 },
            Reads::Va(VaGlyph::Wave(VaOsc::One)) => Gauge::Switch { on: 10.0 },
            Reads::Va(VaGlyph::Wave(VaOsc::Two)) => Gauge::Switch { on: 11.0 },
            Reads::Va(VaGlyph::Mode) => Gauge::Switch { on: 12.0 },
            Reads::Va(VaGlyph::Blend) => Gauge::Switch { on: 13.0 },
            Reads::Tape => Gauge::Switch { on: 14.0 },
            Reads::Lfo => Gauge::Switch { on: 15.0 },
            Reads::Drum => Gauge::Switch { on: 16.0 },
        };
        assert_eq!(gauge(g, 0.25, ValFmt::Bi, composite), want, "{g:?}");
    }
}

/// Semitones to staff steps, spelled in C major: sharps up, flats down,
/// an octave 7 steps, wrapping past it.
#[test]
fn staff_note_spells_semitones_in_c_major() {
    // −24..=24: (spelling, step); ♯ up, ♭ down, wrapping past ±12.
    const SPELT: [(&str, i8); 49] = [
        ("C", -7),
        ("Db", -6),
        ("D", -6),
        ("Eb", -5),
        ("E", -5),
        ("F", -4),
        ("Gb", -3),
        ("G", -3),
        ("Ab", -2),
        ("A", -2),
        ("Bb", -1),
        ("B", -1),
        ("C", -7),
        ("Db", -6),
        ("D", -6),
        ("Eb", -5),
        ("E", -5),
        ("F", -4),
        ("Gb", -3),
        ("G", -3),
        ("Ab", -2),
        ("A", -2),
        ("Bb", -1),
        ("B", -1),
        ("C", 0),
        ("C#", 0),
        ("D", 1),
        ("D#", 1),
        ("E", 2),
        ("F", 3),
        ("F#", 3),
        ("G", 4),
        ("G#", 4),
        ("A", 5),
        ("A#", 5),
        ("B", 6),
        ("C", 7),
        ("C#", 0),
        ("D", 1),
        ("D#", 1),
        ("E", 2),
        ("F", 3),
        ("F#", 3),
        ("G", 4),
        ("G#", 4),
        ("A", 5),
        ("A#", 5),
        ("B", 6),
        ("C", 7),
    ];
    for (i, (name, step)) in SPELT.into_iter().enumerate() {
        let semis = i as i8 - 24;
        let accidental = match name.as_bytes().get(1) {
            Some(b'#') => Accidental::Sharp,
            Some(b'b') => Accidental::Flat,
            _ => Accidental::Natural,
        };
        assert_eq!(
            StaffNote::of(semis),
            StaffNote { step, accidental },
            "{semis}: {name}"
        );
    }
}

/// The notehead slides between semitones as the value eases; the
/// accidental is the nearest semitone's.
#[test]
fn staff_eases_between_semitones() {
    let fmt = ValFmt::Signed(24);
    let at = |semis: f32| {
        gauge(FocusGlyph::Staff, (semis + 24.0) / 48.0, fmt, |_| {
            Gauge::None
        })
    };
    let staff = |step, accidental| Gauge::Staff { step, accidental };
    assert_eq!(at(0.0), staff(0.0, Accidental::Natural));
    assert_eq!(at(6.0), staff(3.0, Accidental::Sharp));
    assert_eq!(at(-6.0), staff(-3.0, Accidental::Flat));
    // The octave wrap snaps: +12 to +13 is step 7 to 0, never between.
    for semis in [12.25, 12.5, 12.75, -12.25, -12.5, -12.75] {
        let Gauge::Staff { step, .. } = at(semis) else {
            panic!()
        };
        assert_eq!(step, step.round(), "{semis}");
    }
    assert_eq!(at(12.0), staff(7.0, Accidental::Natural));
    assert_eq!(at(1.5), staff(0.5, Accidental::Natural));
    assert!(!at(3.0).animates());
}
