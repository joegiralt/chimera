// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Every committed Source's "what it is" facts.
fn committed_facts() -> Vec<(String, String)> {
    build::sources(std::path::Path::new(SOURCES))
        .unwrap()
        .iter()
        .filter(|s| s.status != source::Status::Placeholder)
        .flat_map(|s| {
            about::of(s)
                .unwrap()
                .into_iter()
                .flat_map(|(label, lines)| std::iter::once(label.to_string()).chain(lines))
                .map(|l| (s.name.as_str().to_string(), l))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn no_fact_falls_back_to_a_question_mark() {
    for (name, l) in committed_facts() {
        assert!(!l.contains('?'), "{name}: {l}");
    }
}

/// No short word leaks onto the page: every word of every committed
/// Sound's facts is a full word (or a number, unit or the unit's own
/// name for a thing: 2040, LP4, REV2, T5), and none is a short word the
/// tables spell out.
#[test]
fn facts_use_full_words() {
    const KNOWN: &[&str] = &[
        "ENGINE",
        "VIRTUAL",
        "ANALOG",
        "MODAL",
        "FM",
        "ALGO",
        "PRISM",
        "FILTER",
        "MODULATED",
        "WAVE",
        "MODE",
        "MIX",
        "SYNC",
        "RING",
        "BITS",
        "XOR",
        "BLEND",
        "SUB",
        "STABILITY",
        "OSC",
        "COARSE",
        "FINE",
        "SHAPE",
        "CUTOFF",
        "RESONANCE",
        "FREQUENCY",
        "LEVEL",
        "CLEAN",
        "LADDER",
        "DIRTY",
        "SEM",
        "LP4",
        "LP2",
        "BP2",
        "REV2",
        "EXPNDR",
        "ENV",
        "LFO",
        "ATTACK",
        "DECAY",
        "SUSTAIN",
        "RELEASE",
        "HOLD",
        "RISE",
        "FALL",
        "LINEAR",
        "LOGARITHMIC",
        "EXPONENTIAL",
        "SINE",
        "TRIANGLE",
        "SAW",
        "SQUARE",
        "RANDOM",
        "RATE",
        "RETRIG",
        "FUNC",
        "VCA",
        "FOLD",
        "FX",
        "AMOUNT",
        "VELOCITY",
        "NOTE",
        "PITCH",
        "OUT",
        "OP",
        "AUDIO",
        "RATIO",
        "OFF",
        "CARRIERS",
        "MODULATORS",
        "ALGORITHM",
        "MORPH",
        "TOWARD",
        "MODEL",
        "EXCITER",
        "STRING",
        "BANK",
        "BOWED",
        "SYMPATHETIC",
        "PLUCK",
        "STRIKE",
        "BOW",
        "EXCITE",
        "COLOR",
        "BURST",
        "FORCE",
        "SPEED",
        "STRUCTURE",
        "BRIGHTNESS",
        "DAMPING",
        "POSITION",
        "MONO",
        "PART",
        "GLIDE",
        "OVERLAPPING",
        "NOTES",
        "SLIDE",
        "THE",
        "OSCILLATORS",
        "DRIFT",
        "HOLDS",
        "THEM",
        "STEADY",
        "SHARP",
        "HALF",
        "CYCLE",
        "DOUBLED",
        "PULSE",
        "TILTED",
        "ROUNDED",
        "SOFT",
        "MS",
        "S",
        "HZ",
        "KHZ",
        "T1",
        "T2",
        "T3",
        "T4",
        "T5",
        "T6",
        "T7",
        "T8",
        // The formant operators (ADR 0131): kinds, cells and slots.
        "FORMANT",
        "BANDWIDTH",
        "WIDTH",
        "NOISE",
        "VOWEL",
        "SLOT",
        "AUTO",
        "F1",
        "F2",
        "F3",
    ];
    // VOWEL's five vowels, by letter: a word only after VOWEL.
    const VOWELS: &[&str] = &["U", "O", "A", "E", "I"];
    let mut odd = std::collections::BTreeSet::new();
    for (name, l) in committed_facts() {
        let mut prev = "";
        for w in l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')) {
            let w = w.trim_matches('.');
            if w.is_empty() {
                continue;
            }
            let after = std::mem::replace(&mut prev, w);
            let alg =
                w.len() > 1 && w.starts_with('A') && w[1..].bytes().all(|b| b.is_ascii_digit());
            let number = w.parse::<f32>().is_ok();
            let vowel = after == "VOWEL" && VOWELS.contains(&w);
            if number || alg || vowel || about::kit_word(after, w) || w == "2040" {
                continue;
            }
            let short = about::WORDS.iter().chain(&about::VALUES).any(|x| x.0 == w);
            if short || !KNOWN.contains(&w.to_uppercase().as_str()) {
                odd.insert(format!("{w} ({name})"));
            }
        }
    }
    assert!(odd.is_empty(), "short or unknown words: {odd:?}");
}

/// The "what it is" lines, flattened.
fn about_text(text: &str) -> String {
    let s = &run(text).unwrap()[0];
    about::of(s)
        .unwrap()
        .into_iter()
        .map(|(label, lines)| format!("{label}: {}", lines.join(" | ")))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn what_it_is_names_a_va_sounds_wave_mode_and_filter() {
    let t = about_text(&format!(
        "{BASE}VA.MODE = \"RING\"\nVA.WAVE1 = \"0.4\"\nFILTER.KIND = \"2040\"\nFILTER.RESO = \"0.3\"\nVA.STAB = \"0.6\"\nmod.VEL = \"VOICEFX.P1 +12\"\nENV2.ATK = \"0.3\"\nmod.ENV2 = \"VA.WAVE1 +48\"\n"
    ));
    assert!(t.contains("ENGINE: VIRTUAL ANALOG"), "{t}");
    assert!(t.contains("WAVE 1 51 · WAVE 2"), "{t}");
    assert!(
        t.contains("MODE RING") && t.contains("BLEND") && t.contains("STABILITY 76"),
        "{t}"
    );
    assert!(
        t.contains("FILTER: 2040 · LP4 · REV2 · CUTOFF 1.20 kHz · RESONANCE 38"),
        "{t}"
    );
    // Each route in plain words, its modulator as the unit shows it.
    assert!(t.contains("LFO 1 (SINE, RATE 1.00 Hz) → CUTOFF +20"), "{t}");
    assert!(t.contains("ENV 2 (ATTACK 26 ms"), "{t}");
    assert!(t.contains(") → WAVE 1 +48"), "{t}");
    assert!(
        about_text(&format!("{BASE}mod.LFO2 = \"VA.FINE2 +10\"\n")).contains("→ OSC 2 FINE +10"),
        "an oscillator's cell by its OSC page"
    );
    assert!(t.contains("VELOCITY → FX AMOUNT +12"), "{t}");
    assert!(t.contains("→ VCA +127"), "{t}");
    assert!(t.contains("STABILITY 76: the oscillators drift"), "{t}");
}

#[test]
fn what_it_is_lists_an_algo_sounds_carriers() {
    let algo = BASE.replace("engine = \"VA\"", "engine = \"ALGO\"");
    let t = about_text(&format!(
        "{algo}ALGO.ALG_A = \"T5\"\nALGO.ALG_B = \"T5\"\nOP_C.LEVEL = \"0\"\n"
    ));
    assert!(t.contains("ENGINE: FM ALGO"), "{t}");
    assert!(t.contains("ALGORITHM T5"), "{t}");
    assert!(
        t.contains("CARRIERS: OP 1 ") && t.contains("OP 3 (OFF)") && t.contains(", OP 5 "),
        "{t}"
    );
    assert!(t.contains("MODULATORS: OP 2 → OP 1 "), "{t}");
    assert!(t.contains("OP 6 → OP 5 "), "{t}");
}

/// The renders play the unit's voice budget (rev V, the build's bus, as
/// `Instrument` admits): a Sound past its voice count steals or waits, so
/// eight held notes of a heavily routed three-FRMT Sound sound fewer than
/// eight, and its 4-note stab fewer than four, where the render budget of
/// old (`u32::MAX`) played them all.
#[test]
fn renders_steal_at_the_units_voice_budget() {
    use chimera_core::hw::MAX_VOICES;
    use chimera_desktop::factory_sounds::source::Script;
    let heavy = &heavy_frmt();
    let n = render::unit_voices(heavy).unwrap();
    assert!(
        n < MAX_VOICES,
        "eight held notes of a heavy three-FRMT Sound: {n}"
    );
    let stab = render::most_voices(heavy, Script::Stab).unwrap();
    assert!(
        stab < 4 && stab <= n,
        "its 4-note stab sounds {stab} of {n}"
    );
    // A plain VA pad (2040 REV2) fits nine on rev V at 80 % (ADR 0343),
    // billed by its notes (ADR 0405), under the pool of twelve (ADR 0341).
    assert_eq!(render::unit_voices(&run(BASE).unwrap()[0]).unwrap(), 9);
}

/// A FRMT operator reads by its formant and width, and the head names
/// the VOWEL every slotted operator follows (ADR 0131).
#[test]
fn what_it_is_names_formant_operators_and_the_vowel() {
    let algo = BASE.replace("engine = \"VA\"", "engine = \"ALGO\"");
    let t = about_text(&format!(
        "{algo}ALGO.ALG_A = \"T5\"\nALGO.ALG_B = \"T5\"\nALGO.VOWEL = \"25\"\nOP_E.WAVE = \"FRMT\"\nOP_E.LEVEL = \"90\"\nOP_E.FRMT = \"69\"\nOP_E.BW = \"72\"\nOP_E.VSLOT = \"F2\"\nOP_C.WAVE = \"NOIS\"\nOP_C.FRMT = \"123\"\nOP_C.RES = \"40\"\nmod.LFO2 = \"ALGO.VOWEL +30, OP_E.BW +10\"\n"
    ));
    assert!(t.contains("ALGORITHM T5 · VOWEL O"), "{t}");
    assert!(
        t.contains("OP 5 (FORMANT 734 Hz, BANDWIDTH 160 Hz, SLOT F2, RATIO 1.00, LEVEL "),
        "{t}"
    );
    assert!(
        t.contains("→ VOWEL +30") && t.contains("OP 5 BANDWIDTH +10"),
        "{t}"
    );
    // A noise band reads by its band and its vowel slot (its centre
    // follows VOWEL), and RES when set; it has no pitch, so no RATIO.
    assert!(
        t.contains("OP 3 (NOISE 3.49 kHz, WIDTH 160 Hz, SLOT AUTO, RESONANCE 40, LEVEL "),
        "{t}"
    );
    let table = about_text(&format!("{algo}ALGO.ALG_A = \"T5\"\nALGO.ALG_B = \"T5\"\n"));
    assert!(!table.contains("VOWEL"), "no formant, no vowel: {table}");
}

#[test]
fn a_tap_route_reads_audio_rate() {
    let algo = BASE.replace("engine = \"VA\"", "engine = \"ALGO\"");
    let t = about_text(&format!("{algo}tap.OP5 = \"FILTER.CUTOFF +45\"\n"));
    assert!(
        t.contains("OP 5 → FILTER FREQUENCY +45 (audio rate)"),
        "{t}"
    );
}

#[test]
fn what_it_is_names_a_modal_sounds_model_and_exciter() {
    let modal = BASE
        .replace("engine = \"VA\"", "engine = \"MODAL\"")
        .replace("mod.ENV1 = \"OUT.VCA +127\"\n", "");
    let t = about_text(&format!(
        "{modal}MODAL.MODE = \"SYMPATHETIC\"\nMODAL.EXCITE = \"0.4\"\nmod.NOTE = \"MODAL.POS +40\"\n"
    ));
    assert!(t.contains("ENGINE: MODAL"), "{t}");
    assert!(
        t.contains("MODEL SYMPATHETIC · EXCITER PLUCK: EXCITE 51"),
        "{t}"
    );
    assert!(t.contains("NOTE → POSITION +40"), "{t}");
}

#[test]
fn glide_and_mono_read_as_modulation() {
    let t = about_text(&format!(
        "{}PITCH.STEAL = \"GLIDE\"\nPITCH.GLIDE_TIME = \"0.5765\"\n",
        BASE.replace("demo = \"poly\"", "demo = \"mono\"")
    ));
    assert!(t.contains("MONO PART, GLIDE 80 ms"), "{t}");
}

#[test]
fn badges_follow_the_source_and_a_placeholder_has_no_players() {
    let crc = source::approval_crc(&run(BASE).unwrap()[0]).unwrap();
    let approved = &run(&format!("{BASE}approved = \"round 2 {crc:08X}\"\n")).unwrap()[0];
    assert_eq!(approved.badge(crc), source::Badge::Approved);
    let new = &run(BASE).unwrap()[0];
    assert_eq!(new.badge(crc), source::Badge::New);
    let ph = &source::parse(
        &(BASE
            .replace("S9100002", "S9100090")
            .replace("TEST PAD", "VOWEL CHOIR")
            .replace("A TEST PAD: SLOW FILTER", "FORMANT CHOIR: COMING SOON")
            + "status = \"placeholder\"\n"),
        "p.toml",
    )
    .unwrap()[0];
    assert_eq!(ph.badge(0), source::Badge::Placeholder);
    fails(
        &format!("{BASE}status = \"placeholder\"\napproved = \"round 2 {crc:08X}\"\n"),
        15,
        "a placeholder has no Sound to approve",
    );

    let mut a = report(true, false);
    a.badge = source::Badge::Approved;
    a.name = "OLD PAD".into();
    let page = page::page(
        &[report(true, false), a],
        &[],
        std::slice::from_ref(ph),
        &[],
    );
    let at = |w: &str| page.find(w).unwrap_or_else(|| panic!("{w}: {page}"));
    assert!(at("OLD PAD") < at("TEST PAD"), "approved first");
    assert!(at("TEST PAD") < at("VOWEL CHOIR"), "placeholders last");
    assert!(
        page.contains(">NEW<") && page.contains(">PLACEHOLDER<"),
        "{page}"
    );
    let tail = &page[at("VOWEL CHOIR")..];
    assert!(tail.contains("waits on the formant engine"), "{page}");
    assert!(!tail.contains("<audio"), "a placeholder has no players");
    assert!(
        page.contains("ENGINE") && page.contains("VIRTUAL ANALOG"),
        "what it is"
    );
}
