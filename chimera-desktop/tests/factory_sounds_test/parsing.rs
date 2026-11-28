// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const FIX: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/factory_sounds/"
);

fn golden() -> String {
    std::fs::read_to_string(format!("{FIX}golden.toml")).unwrap()
}

#[test]
fn base_passes() {
    run(BASE).unwrap();
}

#[test]
fn golden_builds_to_committed_bytes() {
    let s = source::parse(&golden(), "golden.toml").unwrap();
    assert_eq!(s.len(), 1);
    let bytes = source::file_bytes(&s[0], &STAMP).unwrap();
    let path = format!("{FIX}golden.A");
    if std::env::var_os("GOLDEN_RECORD").is_some() {
        std::fs::write(&path, &bytes).unwrap();
    }
    assert_eq!(
        bytes,
        std::fs::read(&path).unwrap(),
        "GOLDEN_RECORD=1 rewrites"
    );

    // The peek a FACTORY row reads: name, engine, stamp and description.
    let p = peek_library(&bytes, bytes.len() as u32).unwrap();
    assert_eq!(p.name, Some(s[0].name));
    assert_eq!(p.engine, Some(EngineType::Algo));
    assert_eq!(p.stamp, Some(STAMP));
    assert_eq!(p.note, Some(s[0].note));

    // The card decodes it to the Sound the Source describes.
    let mut st = MemStore::new(1);
    let v = st.mount().unwrap();
    st.make_dir(v, Dir::Chimera).unwrap();
    st.make_dir(v, Dir::Sounds).unwrap();
    let f = FileName::new(Dir::Sounds, b"S9100001", b"A").unwrap();
    st.write(v, f, &mut |sink| sink.put(&bytes)).unwrap();
    let mut got = Sound::neutral(EngineType::Modal);
    let h = Card::new()
        .run(&mut st, |s, r| {
            Ok::<_, chimera_core::storage::LoadError>(load_file(
                s,
                r,
                f,
                &mut SoundDecoder::new(&mut got),
            ))
        })
        .unwrap()
        .result
        .unwrap()
        .unwrap();
    assert_eq!(h.kind, FileKind::Sound);
    assert_eq!(
        sound_crc(&got),
        sound_crc(&source::to_sound(&s[0]).unwrap())
    );
}

#[test]
fn fmt_is_idempotent() {
    let g = golden();
    let once = source::fmt(&g, "golden.toml").unwrap();
    assert_eq!(source::fmt(&once, "golden.toml").unwrap(), once);
    // A display comment on a value line, ignored on read.
    let cut = once
        .lines()
        .find(|l| l.starts_with("FILTER.CUTOFF"))
        .unwrap();
    assert!(cut.contains("  # "), "{cut}");
    let crc = |t: &str| sound_crc(&source::to_sound(&source::parse(t, "g").unwrap()[0]).unwrap());
    assert_eq!(crc(&once), crc(&g));
}

/// Every committed Source is `fmt`'s canonical text: each raw value
/// carries its display.
#[test]
fn every_committed_source_is_canonical() {
    for f in build::SOUND_FILES {
        let text = std::fs::read_to_string(format!("{SOURCES}/{f}")).unwrap();
        let canon = source::fmt(&text, f).unwrap();
        let first = text.lines().zip(canon.lines()).position(|(a, b)| a != b);
        assert_eq!(
            canon, text,
            "{f}: line {first:?}: run `just factory-sounds fmt`"
        );
    }
}

/// An author's comment on a param line stays, after the display; a stale
/// display is refreshed, never kept beside the new one.
#[test]
fn fmt_keeps_author_comments() {
    let line = |t: &str| {
        let f = source::fmt(t, "t.toml").unwrap();
        assert_eq!(source::fmt(&f, "t.toml").unwrap(), f, "idempotent");
        f.lines().nth(8).unwrap().to_string()
    };
    let cut = |c: &str| base_with(9, &format!("FILTER.CUTOFF = \"1200\"{c}"));
    assert_eq!(
        line(&cut("  # opens on the swell")),
        "FILTER.CUTOFF = \"1200\"  # 1.20 kHz  # opens on the swell"
    );
    assert_eq!(
        line(&cut("  # 2.40 kHz  # opens")),
        "FILTER.CUTOFF = \"1200\"  # 1.20 kHz  # opens"
    );
    assert_eq!(
        line(&cut("  # 2.40 kHz")),
        "FILTER.CUTOFF = \"1200\"  # 1.20 kHz"
    );
    assert_eq!(line(&cut("")), "FILTER.CUTOFF = \"1200\"  # 1.20 kHz");
}

/// A Source whose tables don't parse, or whose Sound doesn't build, is
/// left as written: `fmt` names the line and strips nothing.
#[test]
fn fmt_refuses_a_source_that_does_not_build() {
    let e = source::fmt(&base_with(9, r#"FILTER.CUTOFF = "1e9""#), "bad.toml").unwrap_err();
    assert!(e.contains("bad.toml:9:"), "{e}");
    let e = source::fmt(&base_with(9, "FILTER.CUTOFF = 1200"), "bad.toml").unwrap_err();
    assert!(e.contains("bad.toml:9:"), "{e}");
}

#[test]
fn text_sound_text_identical() {
    let g = golden();
    let s = source::parse(&g, "golden.toml").unwrap();
    let authored: Vec<String> = g
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(" = ")?;
            k.contains('.')
                .then(|| format!("{k} = {}", v.split("  #").next().unwrap()))
        })
        .collect();
    assert_eq!(source::lines(&source::patch(&s[0]).unwrap()), authored);
}

#[test]
fn trim_moves_the_output_level() {
    let s = &source::parse(&golden(), "golden.toml").unwrap()[0];
    assert!(s.trim < 0.0);
    let (p, t) = (source::patch(s).unwrap(), source::to_sound(s).unwrap());
    let want = p.params.out.volume * 10f32.powf(s.trim / 20.0);
    assert!((t.params.out.volume - want).abs() < 1e-6);
}

#[test]
fn every_committed_source_builds() {
    let s = build::sources(std::path::Path::new(SOURCES)).unwrap();
    source::check(&s).unwrap();
    chimera_desktop::factory_sounds::phrase::sweeps(&s).unwrap();
    source::public(&s).unwrap();
    let (files, man) = build::files(&s, &STAMP).unwrap();
    assert_eq!(files.len(), man.sounds.len());
    assert!(man.json().starts_with('{'));
}

/// MIDI map spec § 9, ADR 0250: every built Source carries its engine's
/// default map, and one whose LFO 1 moves something keeps CC 1 → LFO 1
/// DEPTH, the wheel it was voiced with.
#[test]
fn every_factory_source_has_the_default_map() {
    use chimera_core::midi_map::{Input, default_for, wheel_map_for};
    use chimera_core::modulation::{FixedCol, ModSource};
    let s = build::sources(std::path::Path::new(SOURCES)).unwrap();
    assert!(!s.is_empty());
    let cc1 = Input::cc(1).unwrap();
    let mut wheeled = 0;
    for x in &s {
        let snd = source::to_sound(x).unwrap();
        let (m, l) = (&snd.mod_state, ModSource::Lfo1.index());
        let lfo1 = (0..m.num_dests()).any(|d| m.amount(l, d) != 0)
            || FixedCol::ALL.iter().any(|&c| m.fixed_amount(l, c) != 0);
        let want = if lfo1 {
            wheel_map_for(x.engine)
        } else {
            default_for(x.engine)
        };
        assert!(snd.map == want, "{:?}", x.name);
        assert_eq!(
            snd.map.entries().iter().any(|b| b.input == cc1),
            lfo1,
            "{:?}",
            x.name
        );
        wheeled += usize::from(lfo1);
    }
    assert!(wheeled > 0, "some Sounds play the wheel");
}

/// Spec § 8: every committed description fits FACTORY's line as drawn.
#[test]
fn every_committed_description_fits_the_drawn_width() {
    use chimera_core::ui::browser::{NOTE_W, note_width};
    let s = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let wide: Vec<_> = s
        .iter()
        .map(|s| (s.note.as_str(), note_width(s.note.as_str())))
        .filter(|&(_, w)| w > NOTE_W)
        .collect();
    assert!(wide.is_empty(), "past {NOTE_W} px: {wide:?}");
    assert!(!s.is_empty());
}

/// What the build used to take silently now fails at its line.
#[test]
fn another_engines_param_or_route_fails() {
    fails(&base_with(9, r#"ALGO.MORPH = "0.5""#), 9, "ALGO.MORPH");
    fails(
        &base_with(10, r#"mod.LFO1 = "MODAL.BRIGHT +20""#),
        10,
        "MODAL.BRIGHT",
    );
}

#[test]
fn a_destination_twice_in_one_line_fails() {
    let t = base_with(10, r#"mod.LFO1 = "FILTER.CUTOFF +20, FILTER.CUTOFF -5""#);
    fails(&t, 10, "FILTER.CUTOFF twice");
}

#[test]
fn an_amount_of_zero_fails() {
    fails(
        &base_with(10, r#"mod.LFO1 = "FILTER.CUTOFF 0""#),
        10,
        "FILTER.CUTOFF 0",
    );
}

#[test]
fn an_envelope_closing_the_vca_fails() {
    fails(
        &base_with(12, r#"mod.ENV1 = "OUT.VCA -127""#),
        12,
        "OUT.VCA -127",
    );
}

#[test]
fn a_home_note_is_spelled_as_the_unit_spells_it() {
    for bad in ["B#3", "E#3", "C+3", "C#+3", "C 3", "C"] {
        fails(&base_with(8, &format!("home = \"{bad}\"")), 8, bad);
    }
    for (good, n) in [("C3", 48), ("C#3", 49), ("B3", 59), ("C-1", 0), ("G9", 127)] {
        let s = source::parse(&base_with(8, &format!("home = \"{good}\"")), "t").unwrap();
        assert_eq!(s[0].home, n, "{good}");
    }
}

#[test]
fn unknown_ident() {
    fails(&base_with(9, r#"FILTER.FREQ = "1200""#), 9, "FILTER.FREQ");
    fails(&base_with(9, r#"FILTR.CUTOFF = "1200""#), 9, "FILTR.CUTOFF");
    fails(&base_with(9, r#"FILTER.KIND = "MOOG""#), 9, "MOOG");
    fails(
        &base_with(10, r#"mod.LFO9 = "FILTER.CUTOFF +20""#),
        10,
        "LFO9",
    );
    fails(&base_with(6, r#"demo = "stereo""#), 6, "stereo");
    fails(&base_with(7, r#"plays = "long arp""#), 7, "arp");
    fails(&base_with(8, r#"home = "H3""#), 8, "H3");
    fails(&base_with(4, r#"engine = "TAPE""#), 4, "TAPE");
}

#[test]
fn unroutable_destination() {
    fails(
        &base_with(10, r#"mod.LFO1 = "FILTER.CUTOFF +20, FILTER.KIND +20""#),
        10,
        "FILTER.KIND",
    );
    fails(
        &base_with(10, r#"mod.LFO1 = "FILTER.CUTOFF +200""#),
        10,
        "+200",
    );
    // A tap reads an ALGO operator, into the filter's fixed columns only.
    let algo = base_with(4, r#"engine = "ALGO""#);
    let tap = |t: &str| {
        algo.lines()
            .enumerate()
            .map(|(i, l)| if i + 1 == 10 { t } else { l })
            .collect::<Vec<_>>()
            .join("\n")
    };
    run(&tap(r#"tap.OP5 = "FILTER.CUTOFF +40""#)).unwrap();
    fails(&tap(r#"tap.OP5 = "ALGO.MORPH +40""#), 10, "ALGO.MORPH");
    fails(&tap(r#"tap.OP3 = "FILTER.CUTOFF +40""#), 10, "OP3");
    fails(
        &base_with(10, r#"tap.OP5 = "FILTER.CUTOFF +40""#),
        10,
        "ALGO",
    );
}

#[test]
fn duplicate_id() {
    let two = format!("{BASE}\n{}", BASE.replace("TEST PAD\"", "OTHER PAD\""));
    fails(&two, 16, "S9100002");
}

#[test]
fn duplicate_name() {
    let two = format!("{BASE}\n{}", BASE.replace("S9100002", "S9100003"));
    fails(&two, 17, "TEST PAD");
}

#[test]
fn id_outside_range() {
    for id in ["S9000005", "S9200000", "S0000005", "S9099999", "X9100002"] {
        fails(&base_with(2, &format!("id = \"{id}\"")), 2, id);
    }
    for id in ["S9100001", "S9199999"] {
        run(&base_with(2, &format!("id = \"{id}\""))).unwrap();
    }
}

#[test]
fn retired_ids_refused() {
    for id in ["S9100028", "S9100029", "S9100030", "S9100060"] {
        fails(&base_with(2, &format!("id = \"{id}\"")), 2, "retired");
    }
    run(&base_with(2, "id = \"S9100031\"")).unwrap();
}

#[test]
fn public_takes_port_ids() {
    // The ports ship public (ADR 0138): their ids are ordinary ids now.
    for id in ["S9100009", "S9100010", "S9100025", "S9100026"] {
        run(&base_with(2, &format!("id = \"{id}\""))).unwrap();
    }
}

#[test]
fn description_too_wide() {
    let wide = "W".repeat(38);
    assert!(wide.len() <= 40);
    assert!(text_width(&FONT_LABEL, &wide, LABEL_TRACKING) > CONTENT_W);
    fails(&base_with(5, &format!("note = \"{wide}\"")), 5, "wide");
    fails(
        &base_with(5, &format!("note = \"{}\"", "I".repeat(41))),
        5,
        "40",
    );
}

#[test]
fn description_bad_char() {
    fails(&base_with(5, r#"note = "A TEST PAD!""#), 5, "note");
    fails(&base_with(5, r#"note = "a test pad""#), 5, "note");
    fails(&base_with(5, r#"note = """#), 5, "note");
}

#[test]
fn public_refuses_from() {
    let ported = format!("{BASE}from = \"tx81z 1a2b3c4d #12\"\nedits = \"filter: 2040\"\n");
    // Parses (the private build reads it), but the public set refuses it.
    source::parse(&ported, "bad.toml").unwrap();
    fails(&ported, 14, "from");
    // An `edits` line alone is a port's hint too.
    fails(&format!("{BASE}edits = \"filter: 2040\"\n"), 14, "edits");
}

#[test]
fn placeholder_skipped() {
    let two = format!(
        "{BASE}\n{}status = \"placeholder\"\n",
        BASE.replace("S9100002", "S9100003")
            .replace("TEST PAD\"", "VOCAL TWO\"")
    );
    let s = run(&two).unwrap();
    assert_eq!(s[1].status, source::Status::Placeholder);
    let (files, man) = build::files(&s, &STAMP).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(man.sounds.len(), 1);
    assert_eq!(files[0].0, "S9100002.A");
    // It still reserves its id and name.
    let clash = format!(
        "{BASE}\n{}status = \"placeholder\"\n",
        BASE.replace("S9100002", "S9100003")
    );
    fails(&clash, 17, "TEST PAD");
}

/// `fmt`'s comment for `key` in `text`.
fn comment(text: &str, key: &str) -> String {
    let f = source::fmt(text, "t.toml").unwrap();
    let l = f.lines().find(|l| l.starts_with(key)).unwrap();
    l.split("  # ").nth(1).unwrap_or("").to_string()
}

/// The page's own readout of `v` in `block`'s param `id` on `panel`.
fn on_panel(panel: &mod_panel::ModPanel, id: ParamId, spec_of: &[ParamSpec], v: f32) -> String {
    let fmt = panel
        .slots
        .iter()
        .flatten()
        .find_map(|c| match *c {
            mod_panel::PanelSlot::Param { id: i, fmt, .. } if i == id => Some(fmt),
            _ => None,
        })
        .unwrap();
    let spec = spec_of.iter().find(|s| s.id == id).unwrap();
    let mut b = FmtBuf::new();
    fmt_val(&mut b, spec.normalize(v), fmt);
    b.as_str().to_string()
}

/// FORMANT, BW and VOWEL read their stored value, as the renderer
/// gives them (`ValFmt::LogHz`, `ValFmt::Vowel`).
#[test]
fn fmt_reads_formant_hz_and_the_vowel_letter() {
    let algo = BASE.replace("engine = \"VA\"", "engine = \"ALGO\"");
    let t = format!(
        "{algo}ALGO.VOWEL = \"25\"\nOP_E.WAVE = \"FRMT\"\nOP_E.FRMT = \"83\"\nOP_E.BW = \"96\"\n"
    );
    run(&t).unwrap();
    assert_eq!(comment(&t, "ALGO.VOWEL"), "O");
    assert_eq!(comment(&t, "OP_E.FRMT"), "1.10 kHz");
    assert_eq!(comment(&t, "OP_E.BW"), "320 Hz");
}

#[test]
fn fmt_reads_as_the_page_draws() {
    // CLASSIC LFO RATE, and a type-B ENV's RISE (its RATE under LFO).
    let t = format!(
        "{BASE}LFO1.RATE = \"0.5\"\nENV2.TYPE = \"B\"\nENV2.MODE = \"LFO\"\nENV2.RISE = \"0.3\"\nLFO2.TYPE = \"FUNC\"\nLFO2.RISE = \"0.3\"\n"
    );
    run(&t).unwrap();
    let rate = comment(&t, "LFO1.RATE");
    assert_eq!(
        rate,
        on_panel(
            mod_panel::lfo_panel(LfoKind::Classic),
            LfoParams::RATE,
            &LFO_SPECS,
            0.5
        )
    );
    let rise = comment(&t, "ENV2.RISE");
    assert_eq!(
        rise,
        on_panel(
            mod_panel::env_panel(EnvKind::B(Func::Lfo(LfoForm::Free))),
            EnvParams::RISE,
            &ENV_SPECS,
            0.3
        )
    );
    assert!(rise.ends_with("Hz"), "{rise}");
    let func = comment(&t, "LFO2.RISE");
    assert_eq!(
        func,
        on_panel(
            mod_panel::lfo_panel(LfoKind::Func(LfoForm::Free)),
            LfoParams::RISE,
            &LFO_SPECS,
            0.3
        )
    );
    assert!(func.ends_with("Hz"), "{func}");
}

#[test]
fn trim_out_of_range_fails() {
    // VA's neutral OUT LEVEL is 0.8: +3 dB passes 1.0, the param's top.
    fails(&base_with(11, r#"trim = "+3""#), 11, "OUT LEVEL");
    fails(&base_with(11, r#"trim = "1e30""#), 11, "OUT LEVEL");
    // Never clipped: the check is `trimmed`, which `fmt --level` reuses.
    assert!(source::trimmed(0.8, 3.0).is_err());
    assert!(source::trimmed(0.5, 6.0).is_ok());
    // OUT LEVEL's floor is 0: a cut only nears it, so no low side fails.
    assert!(source::trimmed(0.8, -200.0).is_ok_and(|t| t >= 0.0));
    run(&base_with(11, r#"trim = "+1.9""#)).unwrap();
}
