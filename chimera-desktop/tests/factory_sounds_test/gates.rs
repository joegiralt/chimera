// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Deterministic white noise, ±`amp`.
fn noise(amp: f32, secs: f32) -> Vec<f32> {
    let mut s = 0x2545_f491_u32;
    (0..(secs * SR) as usize)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            amp * (s as f32 / u32::MAX as f32 * 2.0 - 1.0)
        })
        .collect()
}

#[test]
fn scripts_follow_the_spec() {
    let notes = |p: &Plan| p.hits.iter().map(|h| h.note).collect::<Vec<_>>();
    let held = |p: &Plan| p.hits.iter().map(|h| h.off - h.on).collect::<Vec<_>>();
    let v100 = |p: &Plan| p.hits.iter().all(|h| h.vel == 100);

    let bass = phrase::plan(Script::Bass, 36);
    assert_eq!(notes(&bass), [36]);
    assert_eq!(held(&bass), [0.3]);
    assert_eq!(bass.secs, 0.3 + 1.5);
    assert!(v100(&bass));

    let stab = phrase::plan(Script::Stab, 36);
    assert_eq!(notes(&stab), [48, 52, 55, 59], "C3 E3 G3 B3");
    assert!(held(&stab).iter().all(|&h| h == 0.25) && v100(&stab));
    assert!(stab.hits.iter().all(|h| h.on == 0.0));

    let short = phrase::plan(Script::Short, 36);
    assert_eq!(notes(&short), [60], "C4");
    assert_eq!(held(&short), [0.08]);

    let long = phrase::plan(Script::Long, 48);
    assert_eq!(notes(&long), [48]);
    assert_eq!(held(&long), [2.0]);
    assert_eq!(long.secs, 4.0);

    let tex = phrase::plan(Script::Texture, 48);
    assert_eq!(tex.hits.len(), 16);
    for (i, h) in tex.hits.iter().enumerate() {
        assert!(
            (h.on - i as f32 * 0.125).abs() < 1e-6,
            "sixteenths at 120 BPM"
        );
        assert!(h.off <= h.on + 0.125);
    }
    let (lo, hi) = (
        tex.hits.iter().map(|h| h.note).min().unwrap(),
        tex.hits.iter().map(|h| h.note).max().unwrap(),
    );
    assert_eq!((lo, hi), (48, 72), "two octaves from home");
    assert_eq!(tex.hits[0].vel, 40);
    assert_eq!(tex.hits[15].vel, 127);
    assert!(tex.hits.windows(2).all(|w| w[0].vel <= w[1].vel));

    let glide = phrase::plan(Script::Glide, 60);
    assert_eq!(notes(&glide), [36, 43, 48], "C2 G2 C3");
    assert_eq!(glide.mode, Some(PartMode::Mono));
    assert!(
        glide.hits.windows(2).all(|w| w[1].on < w[0].off),
        "overlapping"
    );
    for s in [
        Script::Bass,
        Script::Stab,
        Script::Short,
        Script::Long,
        Script::Texture,
    ] {
        assert_eq!(phrase::plan(s, 48).mode, None, "{s:?} plays the demo mode");
    }
}

#[test]
fn loudness_gate() {
    // Inside −11 ± 2 LU passes unpinned; a pin wins, so one drifted into
    // the band fails.
    for l in [-11.0, -9.0, -13.0] {
        assert_eq!(measure::loudness(l, None), Verdict::Pass, "{l}");
        assert_eq!(
            measure::loudness(l, Some((-16.2, "soft"))),
            Verdict::Fail,
            "{l}"
        );
    }
    for l in [-8.9, -13.1, -30.0, f32::NAN] {
        assert_eq!(measure::loudness(l, None), Verdict::Fail, "{l}");
    }
    // A pinned level holds within ±1 LU of its value, for the ear.
    for l in [-16.2, -15.3, -17.1] {
        assert!(
            matches!(
                measure::loudness(l, Some((-16.2, "a soft pad under the lead"))),
                Verdict::Exempt(why) if why.contains("by ear -16.2") && why.contains("soft pad")
            ),
            "{l}"
        );
    }
    // It fails once it moves.
    for l in [-15.1, -17.3, f32::NAN] {
        assert_eq!(
            measure::loudness(l, Some((-16.2, "soft"))),
            Verdict::Fail,
            "{l}"
        );
    }
}

#[test]
fn a_pinned_level_parses_and_one_inside_the_band_fails() {
    let s = &run(&format!("{BASE}level = \"by ear -16.2: a soft pad\"\n")).unwrap()[0];
    let pin = s.level.as_ref().unwrap();
    assert_eq!(
        (pin.line, pin.lufs, pin.why.as_str()),
        (14, -16.2, "a soft pad")
    );
    assert!(run(BASE).unwrap()[0].level.is_none());
    // The old unpinned form, a bad number, no reason.
    for bad in [
        "by ear: soft",
        "by ear x: soft",
        "by ear -16.2:",
        "by ear -16.2 soft",
    ] {
        fails(&format!("{BASE}level = \"{bad}\"\n"), 14, "level");
    }
    // Pinned inside the band: pointless, so drop it.
    for inside in ["-11.0", "-13.0", "-9.0", "-12.4"] {
        fails(
            &format!("{BASE}level = \"by ear {inside}: soft\"\n"),
            14,
            "drop",
        );
    }
    run(&format!("{BASE}level = \"by ear -13.1: soft\"\n")).unwrap();
}

#[test]
fn fmt_level_keeps_pinned_and_approved_levels() {
    let pinned = format!("{BASE}level = \"by ear -20.0: soft\"\n");
    let two = BASE
        .replace("S9100002", "S9100003")
        .replace("TEST PAD\"", "TEST TWO\"");
    let crc = source::approval_crc(&run(&two).unwrap()[0]).unwrap();
    let approved = format!("{two}approved = \"round 3 {crc:08X}\"\n");
    let free = BASE
        .replace("S9100002", "S9100004")
        .replace("TEST PAD\"", "TEST THREE\"")
        .replace("trim = \"0\"", "trim = \"-6\"");
    // Approved, but changed since: shown NEW, so centred.
    let stale = format!("{free}approved = \"round 3 00000000\"\n")
        .replace("S9100004", "S9100005")
        .replace("TEST THREE\"", "TEST FOUR\"");
    let text = format!("{pinned}\n{approved}\n{free}\n{stale}");
    let all = source::parse(&text, "b.toml").unwrap();
    let out = qa::levelled(&text, &all).unwrap();
    let got = source::parse(&out, "b.toml").unwrap();
    assert_eq!(got[0].trim, 0.0, "pinned: never re-centred");
    assert_eq!(got[0].level, all[0].level);
    assert_eq!(got[1].trim, 0.0, "approved: never re-centred");
    assert_ne!(got[2].trim, -6.0, "the free one is centred");
    assert_ne!(got[3].trim, -6.0, "a changed approval is centred");
}

#[test]
fn limiter_gate() {
    // A single note (the level render, or any script but stab): 1 dB.
    for s in [
        None,
        Some(Script::Long),
        Some(Script::Bass),
        Some(Script::Texture),
    ] {
        assert_eq!(measure::limiter(0.9, s), Verdict::Pass, "{s:?}");
        assert_eq!(measure::limiter(1.1, s), Verdict::Fail, "{s:?}");
    }
    // `stab`, the chord: 3 dB.
    assert_eq!(measure::limiter(2.9, Some(Script::Stab)), Verdict::Pass);
    assert_eq!(measure::limiter(3.1, Some(Script::Stab)), Verdict::Fail);
}

#[test]
fn click_and_finite_gate() {
    // A sine from a zero crossing: no click.
    let clean = sine(220.0, 0.3, 1.0);
    assert_eq!(measure::clicks(&clean, &[0], None).1, Verdict::Pass);
    let mut click = clean.clone();
    click[24_000] += 0.2;
    assert_eq!(
        measure::clicks(&click, &[0], None).1,
        Verdict::Fail,
        "a click"
    );
    let mut nan = clean.clone();
    nan[100] = f32::NAN;
    assert_eq!(
        measure::clicks(&nan, &[0], None).1,
        Verdict::Fail,
        "not finite"
    );
}

#[test]
fn aliasing_gate() {
    for n in [84u8, 96] {
        let f0 = hz(n);
        // A band-limited saw: harmonics only.
        let saw: Vec<f32> = (0..96_000)
            .map(|i| {
                let t = i as f32 / SR;
                (1..)
                    .take_while(|&k| k as f32 * f0 < 20_000.0)
                    .map(|k| (std::f32::consts::TAU * k as f32 * f0 * t).sin() / k as f32)
                    .sum::<f32>()
                    * 0.2
            })
            .collect();
        let (db, v) = measure::aliasing(&saw, f0, true);
        assert_eq!(v, Verdict::Pass, "C{}: {db:.1} dB", n / 12 - 1);
        // An alias 30 dB down, between harmonics.
        let bad: Vec<f32> = saw
            .iter()
            .zip(sine(f0 * 1.37, 0.2 * 0.0316, 2.0))
            .map(|(a, b)| a + b)
            .collect();
        let (db, v) = measure::aliasing(&bad, f0, true);
        assert_eq!(v, Verdict::Fail, "{db:.1} dB");
        assert!(matches!(
            measure::aliasing(&bad, f0, false).1,
            Verdict::Exempt(_)
        ));
    }
}

#[test]
fn tail_gate() {
    // Off at 1 s; silent by 2 s.
    let mut x = sine(220.0, 0.3, 1.0);
    x.extend(
        sine(220.0, 0.3, 1.0)
            .iter()
            .enumerate()
            .map(|(i, v)| v * (-(i as f32) / 8_000.0).exp()),
    );
    x.extend(vec![0.0; 96_000]);
    assert_eq!(measure::tail(&x, 48_000, 2.0).1, Verdict::Pass);
    // A hum that never stops.
    let hum = sine(50.0, 0.01, 5.0);
    let (db, v) = measure::tail(&hum, 48_000, 2.0);
    assert_eq!(v, Verdict::Fail, "{db}");
    // Still ringing at the limit fails; a render too short to reach it too.
    assert_eq!(measure::tail(&x, 48_000, 0.5).1, Verdict::Fail);
    assert_eq!(measure::tail(&x[..96_000], 48_000, 2.0).1, Verdict::Fail);

    // MODAL keeps ringing: 10 s; anything else its release plus 2 s.
    let modal = source::parse(&BASE.replace("\"VA\"", "\"MODAL\""), "m.toml").unwrap();
    let snd = source::to_sound(&modal[0]).unwrap();
    assert_eq!(measure::tail_within(&modal[0], &snd), 10.0);
    let va = source::parse(BASE, "v.toml").unwrap();
    let snd = source::to_sound(&va[0]).unwrap();
    let w = measure::tail_within(&va[0], &snd);
    assert!(
        (2.0..3.0).contains(&w),
        "VA's neutral release (300 ms) + 2 s: {w}"
    );
    // The VCA follows ENV 2 too, its release 4.5 s (MED at 0.9): the
    // longest release routed to the VCA sets the limit.
    let env2 = format!("{BASE}ENV2.REL = \"0.9\"\nmod.ENV2 = \"OUT.VCA +127\"\n");
    let s = source::parse(&env2, "e.toml").unwrap();
    let snd = source::to_sound(&s[0]).unwrap();
    let w = measure::tail_within(&s[0], &snd);
    assert!((6.0..7.0).contains(&w), "ENV 2's 4.5 s + 2 s: {w}");
    // An ENV 2 not routed to the VCA does not count.
    let free = format!("{BASE}ENV2.REL = \"0.9\"\n");
    let s = source::parse(&free, "e.toml").unwrap();
    let snd = source::to_sound(&s[0]).unwrap();
    assert!(measure::tail_within(&s[0], &snd) < 3.0);
}

#[test]
fn tap_gate() {
    let a = noise(0.3, 1.0);
    // The same noise, its top lowpassed away (a one-pole at ~500 Hz).
    let mut y = 0.0;
    let dull: Vec<f32> = a
        .iter()
        .map(|&v| {
            y += 0.065 * (v - y);
            y
        })
        .collect();
    let (ba, bd) = (measure::erb_bands(&a), measure::erb_bands(&dull));
    let err = measure::spectral_error(&ba, &bd);
    assert_eq!(measure::tap(err), Verdict::Pass, "{err:.1} dB");
    let same = measure::erb_bands(&a.iter().map(|v| v * 1.05).collect::<Vec<_>>());
    let err = measure::spectral_error(&ba, &same);
    assert_eq!(
        measure::tap(err),
        Verdict::Fail,
        "{err:.1} dB: the tap is inaudible"
    );
}

#[test]
fn samey_flags_pair_within_3db_on_32_erb() {
    let a = noise(0.3, 1.0);
    let b: Vec<f32> = a.iter().map(|v| v * 1.1).collect(); // +0.8 dB
    let c = sine(440.0, 0.3, 1.0);
    let bands: Vec<[f32; 32]> = [&a, &b, &c].iter().map(|x| measure::erb_bands(x)).collect();
    assert_eq!(bands[0].len(), measure::ERB_BANDS);
    assert_eq!(measure::samey(&bands), vec![(0, 1)]);
    // 4 dB louder everywhere is not samey.
    let d: Vec<f32> = a.iter().map(|v| v * 1.585).collect();
    assert!(measure::samey(&[bands[0], measure::erb_bands(&d)]).is_empty());
}

#[test]
fn a_failing_sound_is_skipped_from_the_page() {
    let d = scratch_ledger("ledger-page");
    assert!(page::write(&d, &[report(true, false)], &[], &[], &[], true).unwrap());
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(page.contains("TEST PAD") && page.contains("A TEST PAD: SLOW FILTER"));
    assert!(page.contains("POLY") && page.contains("-11.0 LUFS"));
    assert!(
        page.contains("\"renders/S9100002-long.wav\""),
        "relative paths"
    );
    assert!(d.join("renders/S9100002-long.wav").is_file());
    assert!(
        !page.contains("PRIVATE"),
        "no private section without ports"
    );
    assert!(d.join("report.txt").is_file());
    assert!(!d.join("index.html").exists(), "never index.html");

    // The public ledger refuses a port; ports page in their own ledger,
    // under PRIVATE, with their edits.
    let e = page::write(
        &d,
        &[report(true, false), report(true, true)],
        &[],
        &[],
        &[],
        true,
    )
    .unwrap_err();
    assert!(e.contains("S9100002") && e.contains("private"), "{e}");
    let pd = scratch_ledger("ledger-page-private");
    assert!(page::write_private(&pd, &[report(true, true)], &[], true).unwrap());
    let page = std::fs::read_to_string(pd.join("listening.html")).unwrap();
    assert!(page.contains("<h2>PRIVATE</h2>"), "{page}");
    assert!(
        page.contains("edits: filter: 2040 instead of open<") && !page.contains("not verified"),
        "{page}"
    );
    assert!(
        page::write_private(&pd, &[report(true, false)], &[], true).is_err(),
        "the private ledger holds ports only"
    );

    // One failing Sound: off the page, named in the report; the rest stay.
    let mut bad = report(false, false);
    bad.name = "BAD PAD".into();
    bad.id = source::parse(&BASE.replace("S9100002", "S9100003"), "b.toml").unwrap()[0].id;
    // An old render of it, from a run when it passed.
    std::fs::write(d.join("renders/S9100003-long.wav"), b"old").unwrap();
    assert!(!page::write(&d, &[report(true, false), bad], &[], &[], &[], true).unwrap());
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(
        page.contains("<h3>TEST PAD") && !page.contains("<h3>BAD PAD"),
        "{page}"
    );
    let txt = std::fs::read_to_string(d.join("report.txt")).unwrap();
    assert!(txt.contains("FAIL") && txt.contains("S9100003"), "{txt}");
    assert!(txt.contains("off the page: S9100003 BAD PAD"), "{txt}");
    assert!(
        page.contains("Off the page (a gate failed, see report.txt): S9100003 BAD PAD"),
        "the page names what it left off: {page}"
    );
    assert!(page.contains("class=\"flag\">Off the page"), "flagged");
    // Its old renders are not published as current.
    assert!(
        !d.join("renders/S9100003-long.wav").exists(),
        "a dropped Sound's WAV removed"
    );
    assert!(!page.contains("S9100003-long.wav"));
    assert!(
        d.join("renders/S9100002-long.wav").is_file(),
        "the passing one's stays"
    );

    // A failing run without --wav removes the old page: it could show the
    // failing Sound as passed.
    assert!(page::write(&d, &[report(true, false)], &[], &[], &[], true).unwrap());
    assert!(d.join("listening.html").is_file());
    assert!(!page::write(&d, &[report(false, false)], &[], &[], &[], false).unwrap());
    assert!(!d.join("listening.html").exists(), "no stale page");
}

/// The page and its renders are this run's: a passing run without --wav
/// leaves no old page, a dropped Sound's WAVs go, and no Sounds at all
/// fails rather than passing.
#[test]
fn the_page_never_outlives_its_run() {
    let d = scratch_ledger("ledger-lifecycle");
    assert!(page::write(&d, &[report(true, false)], &[], &[], &[], true).unwrap());
    // An orphan: the render of a Sound no Source holds any more.
    std::fs::write(d.join("renders/S9100099-long.wav"), b"old").unwrap();
    std::fs::write(d.join("renders/P0000009-1-hats.wav"), b"old").unwrap();
    assert!(page::write(&d, &[report(true, false)], &[], &[], &[], true).unwrap());
    assert!(
        !d.join("renders/S9100099-long.wav").exists(),
        "orphan Sound WAV"
    );
    assert!(
        !d.join("renders/P0000009-1-hats.wav").exists(),
        "orphan demo WAV"
    );
    assert!(d.join("renders/S9100002-long.wav").is_file());
    // Passing, without --wav: the old page would show old renders.
    assert!(page::write(&d, &[report(true, false)], &[], &[], &[], false).unwrap());
    assert!(!d.join("listening.html").exists(), "no stale page");
    let e = page::write(&d, &[], &[], &[], &[], true).unwrap_err();
    assert!(e.contains("no Sounds"), "{e}");
    let e = page::write_private(&d, &[], &[], true).unwrap_err();
    assert!(e.contains("no Sounds"), "{e}");
}

/// PRISM's nine factory Sounds, as the prototype the owner approved, each
/// Sound's tones raised by one common gain, through every gate (loudness,
/// limiter, DC, click, aliasing, tail). `QUIET` Sounds are held under the
/// reference by the limiter: at −11 LUFS their stab or single note takes
/// more than its 3 or 1 dB, so their common gain stops where it passes;
/// their loudness is printed, not held.
const QUIET: [&str; 6] = [
    "BELL PAD",
    "BRASS",
    "DIGI PIANO",
    "VOICE STAC",
    "WOOD MALLET",
    "PLUCK BASS",
];

#[test]
fn prism_sounds_pass_their_gates() {
    let text = std::fs::read_to_string(format!("{SOURCES}/prism.toml")).unwrap();
    let all = source::parse(&text, "prism.toml").unwrap();
    assert_eq!(all.len(), 9, "the nine PRISM Sounds");
    let mut failed = Vec::new();
    for src in &all {
        let report = qa::gates(src).unwrap();
        for gate in &report.gates {
            println!(
                "{} {:?}: {:.2} {:?}",
                report.name, gate.check, gate.value, gate.verdict
            );
            let quiet = gate.check == Check::Loudness && QUIET.contains(&report.name.as_str());
            if gate.verdict == Verdict::Fail && !quiet {
                failed.push(format!(
                    "{} {:?} {:.2}",
                    report.name, gate.check, gate.value
                ));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// A PRISM Sound falls silent within its longest tone's release (A.REL
/// 90, 2.4 s) plus 2 s: its tones shape their own level.
#[test]
fn prism_tail_waits_for_its_longest_tone() {
    let prism = format!(
        "{}TONE_B.T_ON = \"ON\"\nTONE_B.T_AREL = \"90\"\n",
        BASE.replace("\"VA\"", "\"PRISM\"")
    );
    let parsed = source::parse(&prism, "p.toml").unwrap();
    let snd = source::to_sound(&parsed[0]).unwrap();
    let within = measure::tail_within(&parsed[0], &snd);
    assert!((4.4..4.5).contains(&within), "A.REL 2.44 s + 2 s: {within}");
}
