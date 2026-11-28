// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---- Phrase auditions ----

/// Every phrase lies within its bars (four; `sweep` 8 to 16), each note
/// sounding, and stays inside MIDI from any plausible home note (C1 to C6).
#[test]
fn phrases_fit_their_bars_and_midi() {
    assert_eq!(phrase::phrase_steps(Phrase::Bass), phrase::PHRASE_STEPS);
    assert!((8 * 16..=16 * 16).contains(&(phrase::phrase_steps(Phrase::Sweep) as u16)));
    for p in Phrase::ALL {
        let notes = phrase::phrase_notes(p);
        let steps = phrase::phrase_steps(p);
        assert!(!notes.is_empty(), "{p:?}");
        for x in notes {
            assert!(
                x.len >= 1 && x.at as u16 + x.len as u16 <= steps as u16,
                "{p:?} {x:?}"
            );
            assert!((1..=127).contains(&x.vel), "{p:?} {x:?}");
            for home in 24i16..=84 {
                let m = home + x.step as i16;
                assert!((0..=127).contains(&m), "{p:?} {x:?} from {home}");
            }
        }
        let plan = phrase::phrase_plan(p, 36);
        assert_eq!(plan.hits.len(), notes.len());
        assert_eq!(plan.mode, None, "the Sound's demo mode, so MONO glides");
        for (h, x) in plan.hits.iter().zip(notes) {
            assert_eq!(h.note as i16, 36 + x.step as i16);
            assert!((h.on - x.at as f32 * phrase::SIXTEENTH_S).abs() < 1e-6);
            assert!((h.off - (x.at + x.len) as f32 * phrase::SIXTEENTH_S).abs() < 1e-6);
            assert_eq!(h.vel, x.vel);
        }
        let end = plan.hits.iter().map(|h| h.off).fold(0f32, f32::max);
        let bars = steps as f32 * phrase::SIXTEENTH_S;
        assert!(
            (bars - 1.0..=bars).contains(&end),
            "{p:?}: its bars at 120 BPM: {end}"
        );
        assert_eq!(phrase::phrase_secs(p), end);
        assert!(plan.secs > end, "a tail after it");
    }
}

/// A note held past the next one's start: on a MONO Part, a glide.
fn overlaps(p: Phrase) -> usize {
    let n = phrase::phrase_notes(p);
    n.iter()
        .zip(&n[1..])
        .filter(|(a, b)| b.at > a.at && b.at < a.at + a.len)
        .count()
}

#[test]
fn phrases_carry_what_they_show() {
    assert!(overlaps(Phrase::Bass) >= 1, "legato for the glide");
    let vels: Vec<u8> = phrase::phrase_notes(Phrase::Bass)
        .iter()
        .map(|x| x.vel)
        .collect();
    assert!(
        vels.iter().max().unwrap() - vels.iter().min().unwrap() >= 40,
        "velocity routes are heard"
    );
    let bass = phrase::phrase_notes(Phrase::Bass);
    assert!(
        bass.iter()
            .zip(&bass[1..])
            .any(|(a, b)| (a.step - b.step).abs() >= 12),
        "octave jumps"
    );
    let lead = phrase::phrase_notes(Phrase::Lead);
    assert!(overlaps(Phrase::Lead) >= 2, "a couple of slides");
    assert!(lead.iter().any(|x| x.len >= 8), "a held note for vibrato");
    assert!(lead.iter().any(|x| x.len <= 2), "and short ones");
    // `wonky`: a melodic bassline with odd accents and a couple of slides.
    let wonky = phrase::phrase_notes(Phrase::Wonky);
    assert!(overlaps(Phrase::Wonky) >= 2, "a couple of legato slides");
    let wv: Vec<u8> = wonky.iter().map(|x| x.vel).collect();
    assert!(
        wv.iter().max().unwrap() - wv.iter().min().unwrap() >= 40,
        "odd accents"
    );
    assert!(
        wonky.iter().any(|x| x.at % 4 != 0 && x.vel >= 110),
        "an accent off the beat"
    );
    // `acid`: mostly sixteenths, accented, with several slides and a rest.
    let acid = phrase::phrase_notes(Phrase::Acid);
    assert!(overlaps(Phrase::Acid) >= 6, "slides");
    assert!(
        acid.iter().filter(|x| x.len == 1).count() >= acid.len() / 2,
        "mostly single sixteenths"
    );
    let av: Vec<u8> = acid.iter().map(|x| x.vel).collect();
    assert!(
        av.iter().max().unwrap() - av.iter().min().unwrap() >= 40,
        "accents"
    );
    assert!(
        acid.iter().any(|x| x.at % 4 != 0 && x.vel >= 110),
        "an accent off the beat"
    );
    assert!(
        acid.iter()
            .zip(&acid[1..])
            .any(|(a, b)| (a.step - b.step).abs() >= 12),
        "octave jumps"
    );
    // `arp`: syncopated, and clear rather than dense.
    let arp = phrase::phrase_notes(Phrase::Arp);
    assert!(
        arp.iter().filter(|x| x.at % 2 == 1).count() >= 6,
        "onsets on the off-sixteenths"
    );
    assert!(
        arp.iter()
            .any(|x| x.at % 4 != 0 && (x.at / 4) != ((x.at + x.len - 1) / 4)),
        "a note pushed off the beat and tied across it"
    );
    assert!(
        (0..phrase::PHRASE_STEPS)
            .step_by(16)
            .any(|b| arp.iter().all(|x| x.at != b)),
        "a rest on a bar's downbeat"
    );
    assert!(arp.len() <= 40, "clear, not dense: {}", arp.len());
    // `sweep`: two or three long chords, each struck whole (every note at
    // once, held together), so one envelope start swells each chord.
    let sw = phrase::phrase_notes(Phrase::Sweep);
    let mut starts: Vec<u8> = sw.iter().map(|x| x.at).collect();
    starts.dedup();
    assert!((2..=3).contains(&starts.len()), "{starts:?}");
    for at in starts {
        let chord: Vec<_> = sw.iter().filter(|x| x.at == at).collect();
        assert!(chord.len() >= 3, "a chord at {at}");
        assert!(chord.iter().all(|x| x.len == chord[0].len), "held together");
        assert!(chord[0].len >= 32, "held long: {}", chord[0].len);
    }
    let mut chords: Vec<u8> = phrase::phrase_notes(Phrase::Pad)
        .iter()
        .map(|x| x.at)
        .collect();
    chords.dedup();
    assert!((2..=4).contains(&chords.len()), "{chords:?}");
    assert!(
        phrase::phrase_notes(Phrase::Pad).iter().all(|x| x.len >= 8),
        "held chords"
    );
}

#[test]
fn phrase_parses_and_a_va_sound_needs_one() {
    assert_eq!(run(BASE).unwrap()[0].phrase, Some(Phrase::Pad));
    for p in Phrase::ALL {
        // A slow LFO 1 on the cutoff, as `sweep` needs.
        let with = format!("phrase = \"{}\"\nLFO1.RATE = \"0.05\"", p.word());
        let s = run(&base_with(13, &with)).unwrap();
        assert_eq!(s[0].phrase, Some(p));
    }
    fails(&base_with(13, r#"phrase = "jazz""#), 13, "phrase jazz");
    // A VA Sound without one fails on its id line.
    let none = BASE.replace("phrase = \"pad\"\n", "");
    fails(&none, 2, "phrase");
    // ALGO and MODAL may use any or none; a placeholder is not built.
    run(&none.replace("engine = \"VA\"", "engine = \"ALGO\"")).unwrap();
    run(&none.replace("engine = \"VA\"", "engine = \"MODAL\"")).unwrap();
    run(&format!("{none}status = \"placeholder\"\n")).unwrap();
    let algo = base_with(4, r#"engine = "ALGO""#);
    assert_eq!(run(&algo).unwrap()[0].phrase, Some(Phrase::Pad));
}

/// A `sweep` Sound needs a slow swell on the cutoff: a SLOW ENV over each
/// chord, or a slow smooth free LFO whose cycle the phrase holds, at ±16
/// or deeper; else the build fails on its id line.
#[test]
fn a_sweep_needs_a_slow_swell_its_phrase_holds() {
    let sweep = |extra: &str| format!("{}\n{extra}\n", base_with(13, r#"phrase = "sweep""#));
    // BASE's LFO 1 runs at the 1 Hz default: a wobble, not a swell.
    fails(&sweep(""), 2, "sweep");
    // ENV 2 at SLOW: rises 3.7 s, falls 3.3 s, within the 7.9 s chord.
    let env = |atk: &str, sus: &str, amt: &str, speed: &str| {
        sweep(&format!(
            "ENV2.SPEED = \"{speed}\"\nENV2.ATK = \"{atk}\"\nENV2.DEC = \"0.62\"\n\
             ENV2.SUS = \"{sus}\"\nmod.ENV2 = \"FILTER.CUTOFF {amt}\""
        ))
    };
    let ok = phrase::sweep(&run(&env("0.68", "0", "+40", "SLOW")).unwrap()[0]).unwrap();
    assert!(
        matches!(ok, phrase::Swell::Env { rise_s, .. } if rise_s > 3.0),
        "{ok:?}"
    );
    // A closing swell (negative depth) counts too.
    run(&env("0.68", "0", "-40", "SLOW")).unwrap();
    fails(&env("0.68", "0", "+10", "SLOW"), 2, "depth");
    fails(&env("0.68", "0", "+40", "MED"), 2, "SLOW");
    fails(&env("0.3", "0", "+40", "SLOW"), 2, "rises in");
    fails(&env("0.68", "1", "+40", "SLOW"), 2, "sustains");
    fails(&env("0.8", "0", "+40", "SLOW"), 2, "rise and fall");
    // The LFO path.
    let lfo = |hz: &str, extra: &str| {
        sweep(&format!(
            "LFO1.RATE = \"{hz}\"\nENV1.REL = \"0.5\"\n{extra}"
        ))
    };
    assert_eq!(
        phrase::sweep(&run(&lfo("0.05", "")).unwrap()[0]).unwrap(),
        phrase::Swell::Lfo { hz: 0.05 }
    );
    run(&lfo("0.1", "LFO1.SHAPE = \"TRIANGLE\"")).unwrap();
    let slow = 0.9 / phrase::phrase_secs(Phrase::Sweep);
    fails(&lfo(&slow.to_string(), ""), 2, "cycle");
    fails(&lfo("0.05", "LFO1.SHAPE = \"SQUARE\""), 2, "FREE SINE");
    fails(&lfo("0.05", "LFO1.SYNC = \"RETRIG\""), 2, "FREE SINE");
    fails(
        &lfo("0.05", "").replace("FILTER.CUTOFF +20", "FILTER.CUTOFF +10"),
        2,
        "depth",
    );
    fails(
        &lfo("0.05", "ENV1.SPEED = \"FAST\"").replace("ENV1.REL = \"0.5\"", "ENV1.REL = \"0\""),
        2,
        "release",
    );
    // No swell on the cutoff at all.
    let none = lfo("0.05", "").replace("mod.LFO1 = \"FILTER.CUTOFF +20\"", "");
    fails(&none, 2, "sweep");
}

#[test]
fn page_plays_the_phrase_first_and_flags_its_limiter() {
    let d = scratch_ledger("ledger-phrase");
    let phrase = |p: Phrase, limited: f32| qa::Render {
        audition: Audition::Phrase(p),
        stereo: stereo(&sine(220.0, 0.2, 0.5), &sine(220.0, 0.2, 0.5)),
        lufs: -12.0,
        peak_dbfs: [-6.0, -6.0],
        with: vec!["CHORUS"],
        limited_db: Some(limited),
        voices: 1,
    };
    let mut r = report(true, false);
    r.renders.insert(0, phrase(Phrase::Pad, 2.5));
    assert!(page::write(&d, &[r.clone()], &[], &[], &[], true).unwrap());
    assert!(d.join("renders/S9100002-phrase-pad.wav").is_file());
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    let (ph, long) = (
        page.find("PAD PHRASE WITH CHORUS").expect("its label"),
        page.find(">LONG").expect("the long render"),
    );
    assert!(ph < long, "the phrase plays first");
    assert!(page.contains("limiter 2.5 dB") && !page.contains("over the"));
    // A pad over the 3 dB chord bar; a bass over the 1 dB bar.
    r.renders[0] = phrase(Phrase::Pad, 3.4);
    page::write(&d, &[r.clone()], &[], &[], &[], true).unwrap();
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(page.contains("limiter 3.4 dB, over the 3 dB bar"), "{page}");
    r.renders[0] = phrase(Phrase::Bass, 1.4);
    page::write(&d, &[r], &[], &[], &[], true).unwrap();
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(page.contains("BASS PHRASE WITH CHORUS"));
    assert!(page.contains("limiter 1.4 dB, over the 1 dB bar"), "{page}");
}

#[test]
fn a_phrase_that_is_not_finite_fails() {
    let g = |bad: f32| Gate {
        check: Check::Finite(Phrase::Lead),
        value: bad,
        verdict: if bad == 0.0 {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
    };
    let mut r = report(true, false);
    r.gates.push(g(0.0));
    assert!(r.passes());
    r.gates.push(g(3.0));
    assert!(!r.passes());
    assert!(page::report_text(&[r], &[]).contains("finite lead phrase"));
}

/// `harmonic` picks the aliasing gate: an ALGO Source defaults to exempt
/// (inharmonic ratios), and one marked `harmonic = "yes"` (integer-ratio
/// FM) runs it.
#[test]
fn harmonic_flag_picks_the_aliasing_gate() {
    let algo = BASE.replace("engine = \"VA\"", "engine = \"ALGO\"");
    let alias = |text: &str| {
        let s = &run(text).unwrap()[0];
        qa::gates(s)
            .unwrap()
            .gates
            .into_iter()
            .find(|g| g.check == Check::Aliasing(96))
            .expect("an aliasing line")
            .verdict
    };
    assert!(
        matches!(alias(&algo), Verdict::Exempt(why) if why.contains("inharmonic")),
        "ALGO is exempt by default"
    );
    let ran = alias(&format!("{algo}\nharmonic = \"yes\"\n"));
    assert!(
        !matches!(ran, Verdict::Exempt(_)),
        "marked harmonic: {ran:?}"
    );
    let va_no = alias(&format!("{BASE}harmonic = \"no\"\n"));
    assert!(matches!(va_no, Verdict::Exempt(_)), "VA marked inharmonic");
    fails(
        &format!("{BASE}harmonic = \"maybe\"\n"),
        14,
        "harmonic maybe",
    );
}

/// The click gates a Sound's `Clicks` rows.
fn click_gates(r: &qa::Report) -> Vec<&Gate> {
    r.gates
        .iter()
        .filter(|g| matches!(g.check, Check::Clicks(_)))
        .collect()
}

#[test]
fn a_va_ring_sounds_clicks_are_left_to_the_ear() {
    use chimera_desktop::listen::{CLICK_RATIO, click_exempt};
    let mut click = sine(220.0, 0.3, 1.0);
    click[24_000] += 0.2;
    let (ratio, v) = measure::clicks(&click, &[0], Some("VA RING: why"));
    assert!(ratio > CLICK_RATIO, "{ratio}");
    assert_eq!(v, Verdict::Exempt("VA RING: why".into()));
    // Exempt from the bar, not from being finite.
    let mut nan = click.clone();
    nan[100] = f32::NAN;
    assert_eq!(measure::clicks(&nan, &[0], Some("why")).1, Verdict::Fail);

    let ring = &run(&format!("{BASE}VA.MODE = \"RING\"\n")).unwrap()[0];
    let why = click_exempt(&source::to_sound(ring).unwrap()).expect("VA RING is exempt");
    let r = qa::gates(ring).unwrap();
    let gates = click_gates(&r);
    assert_eq!(gates.len(), 2, "long and texture");
    for g in gates {
        assert_eq!(g.verdict, Verdict::Exempt(why.into()), "{:?}", g.check);
    }
    let txt = page::report_text(std::slice::from_ref(&r), &[]);
    assert!(txt.contains(&format!("EXEMPT ({why})")), "{txt}");
    // On the page (its other gates aside: this test Sound is not levelled).
    let mut shown = r.clone();
    shown.gates.retain(|g| matches!(g.check, Check::Clicks(_)));
    let page = page::page(&[shown], &[], &[], &[]);
    assert!(
        page.contains(&format!("class=\"flag\">clicks long: {why}")),
        "{page}"
    );

    // A VA in another mode keeps the bar.
    let saw = qa::gates(&run(BASE).unwrap()[0]).unwrap();
    assert!(click_gates(&saw).iter().all(|g| g.verdict == Verdict::Pass));
}

#[test]
fn residual_against_the_baseline() {
    let old = sine(220.0, 0.2, 0.5);
    assert_eq!(baseline::residual_db(&old, &old), f32::NEG_INFINITY);
    // new − old is a tenth of old: −20 dB.
    let new: Vec<f32> = old.iter().map(|v| v * 1.1).collect();
    assert!((baseline::residual_db(&new, &old) + 20.0).abs() < 0.01);
    // As written: a longer render's extra counts against silence.
    let mut longer = old.clone();
    longer.extend_from_slice(&old);
    assert!(baseline::residual_db(&longer, &old).abs() < 0.01);
    const { assert!(baseline::AUDIO_CHANGED_DB == -40.0) };
}

/// The voice budget is a changed render's cause only when proven: the same
/// render at an unlimited budget sounds more voices than the unit's did.
#[test]
fn the_voice_budget_cause_is_proven() {
    use chimera_desktop::listen::write_wav_stereo;
    let heavy = heavy_frmt();
    let light = run(BASE).unwrap().remove(0);
    let stab = Audition::Script(Script::Stab);
    assert!(qa::over_budget(&heavy, stab).unwrap(), "its stab steals");
    assert!(!qa::over_budget(&light, stab).unwrap());
    assert!(!qa::over_budget(&heavy, Audition::Script(Script::Long)).unwrap());

    let d = scratch_ledger("voice-budget");
    std::fs::create_dir_all(&d).unwrap();
    let mut r = report_approved();
    r.voices = 3;
    r.renders[0].audition = stab;
    let old: Vec<f32> = r.renders[0].stereo.iter().map(|v| v * 0.9).collect();
    write_wav_stereo(&d.join("S9100002-stab.wav"), &old).unwrap();
    let cause = |r: &mut qa::Report, s: &source::Source| {
        baseline::compare(r, &d).unwrap();
        qa::voice_cause(r, s).unwrap();
        page::report_text(std::slice::from_ref(r), &[])
    };
    let txt = cause(&mut r, &heavy);
    assert!(
        txt.contains("voice budget: the unit plays 3 voices"),
        "{txt}"
    );
    let txt = cause(&mut r, &light);
    assert!(
        txt.contains("AUDIO CHANGED") && !txt.contains("voice budget"),
        "{txt}"
    );
}

/// Each Sound's voice count on the unit, in report.txt and on the page.
#[test]
fn the_voice_count_is_printed() {
    let r = report(true, false);
    let txt = page::report_text(std::slice::from_ref(&r), &[]);
    assert!(txt.contains("voices on the unit: 8"), "{txt}");
    let page = page::page(std::slice::from_ref(&r), &[], &[], &[]);
    assert!(
        page.contains("8 VOICES") && page.contains("rev V (480 MHz)"),
        "{page}"
    );
}

#[test]
fn an_engine_change_flags_an_approved_sound() {
    use chimera_desktop::listen::write_wav_stereo;
    let d = scratch_ledger("baseline");
    std::fs::create_dir_all(&d).unwrap();
    let wav = d.join("S9100002-long.wav");
    let mut r = report(true, false);
    r.badge = source::Badge::Approved;
    let flagged = |r: &qa::Report| {
        page::page(std::slice::from_ref(r), &[], &[], &[])
            .contains("class=\"flag\">AUDIO CHANGED BY ENGINE UPDATE: re-listen")
    };

    // The same render: no flag.
    write_wav_stereo(&wav, &r.renders[0].stereo).unwrap();
    baseline::compare(&mut r, &d).unwrap();
    let b = r.baseline.clone().expect("compared");
    assert_eq!(b.changed(), None);
    assert!(b.missing.is_empty());
    assert!(!flagged(&r));

    // The baseline at 0.9 of it: −19.1 dB, flagged, still APPROVED.
    let old: Vec<f32> = r.renders[0].stereo.iter().map(|v| v * 0.9).collect();
    write_wav_stereo(&wav, &old).unwrap();
    baseline::compare(&mut r, &d).unwrap();
    let (a, db) = r.baseline.as_ref().unwrap().changed().expect("flagged");
    assert_eq!(a, Audition::Script(Script::Long));
    assert!((db + 19.08).abs() < 0.2, "{db}");
    assert!(flagged(&r));
    let page = page::page(std::slice::from_ref(&r), &[], &[], &[]);
    assert!(page.contains(">APPROVED<"), "the badge stays");
    let txt = page::report_text(std::slice::from_ref(&r), &[]);
    assert!(
        txt.contains("AUDIO CHANGED BY ENGINE UPDATE: re-listen (worst -19.1 dB: long)"),
        "{txt}"
    );

    // A NEW Sound is not compared; without a baseline nothing is.
    let mut new = report(true, false);
    baseline::compare(&mut new, &d).unwrap();
    assert!(new.baseline.is_none() && !flagged(&new));

    // No baseline file: no flag, and a note.
    std::fs::remove_file(&wav).unwrap();
    baseline::compare(&mut r, &d).unwrap();
    let b = r.baseline.clone().unwrap();
    assert_eq!(b.changed(), None);
    assert_eq!(b.missing, vec![Audition::Script(Script::Long)]);
    assert!(!flagged(&r));
    let txt = page::report_text(std::slice::from_ref(&r), &[]);
    assert!(
        txt.contains("baseline: no S9100002-long.wav, not compared"),
        "{txt}"
    );
}

#[test]
fn free_lfos_name_their_routes() {
    let snd = |t: &str| source::to_sound(&run(t).unwrap()[0]).unwrap();
    assert_eq!(about::free_lfos(&snd(BASE)), vec!["LFO 1 on CUTOFF"]);
    let retrig = format!("{BASE}LFO1.SYNC = \"RETRIG\"\n");
    assert!(
        about::free_lfos(&snd(&retrig)).is_empty(),
        "RETRIG runs its own"
    );
}

#[test]
fn bisected_causes_name_the_change_and_coherent_ones_lead() {
    use chimera_desktop::listen::write_wav_stereo;
    let d = scratch_ledger("causes");
    std::fs::create_dir_all(&d).unwrap();
    // Two approved Sounds, each 0.9 of its baseline (-19.1 dB).
    let mut drift = report(true, false);
    drift.badge = source::Badge::Approved;
    let mut other = drift.clone();
    other.name = "OTHER PAD".into();
    other.id = source::parse(&BASE.replace("S9100002", "S9100003"), "b.toml").unwrap()[0].id;
    for r in [&drift, &other] {
        let old: Vec<f32> = r.renders[0].stereo.iter().map(|v| v * 0.9).collect();
        write_wav_stereo(&d.join(format!("{}-long.wav", r.id)), &old).unwrap();
    }
    std::fs::write(
        d.join("causes.txt"),
        "# id, then each change it bisects to and its residual\nS9100002 #489 -14.6\nS9100003 #485 -24.1 #489 -3.0\n",
    )
    .unwrap();
    baseline::compare(&mut drift, &d).unwrap();
    baseline::compare(&mut other, &d).unwrap();
    let lines = drift.baseline.as_ref().unwrap().lines(&drift.free_lfos);
    assert_eq!(
        lines,
        vec![
            "AUDIO CHANGED BY ENGINE UPDATE: re-listen".to_string(),
            "LFO MOTION CHANGED -14.6 dB: #489 FREE LFO 1 on CUTOFF now runs on the Part clock"
                .into(),
        ]
    );
    let lines = other.baseline.as_ref().unwrap().lines(&other.free_lfos);
    assert!(
        lines.contains(
            &"TIMBRE CHANGED -24.1 dB: #485 the sub flips at the shaped saw's edge".into()
        ),
        "{lines:?}"
    );
    assert!(lines.contains(
        &"LFO MOTION CHANGED -3.0 dB: #489 FREE LFO 1 on CUTOFF now runs on the Part clock".into()
    ));

    // Both coherent: Source order. A near-0 dB cause alone goes after.
    let mut near = drift.clone();
    near.name = "NEAR PAD".into();
    near.baseline.as_mut().unwrap().causes[0].1 = -2.0;
    let page = page::page(&[near.clone(), other.clone(), drift.clone()], &[], &[], &[]);
    let at = |w: &str| page.find(w).unwrap_or_else(|| panic!("{w}: {page}"));
    assert!(at("<h3>OTHER PAD") < at("<h3>TEST PAD"), "Source order");
    assert!(at("<h3>TEST PAD") < at("<h3>NEAR PAD"), "coherent first");
    assert!(page.contains("class=\"flag\">LFO MOTION CHANGED -14.6 dB"));
    assert!(
        page.contains("coherent drift, not timbre"),
        "the page says what it measures"
    );
    let txt = page::report_text(&[near, other, drift], &[]);
    assert!(txt.contains("TIMBRE CHANGED -24.1 dB: #485"), "{txt}");
    assert!(txt.contains("coherent drift, not timbre"), "{txt}");

    // A change the tool does not know fails at its line.
    std::fs::write(d.join("causes.txt"), "S9100002 #999 -3.0\n").unwrap();
    let e = baseline::compare(&mut report_approved(), &d).unwrap_err();
    assert!(e.contains("causes.txt:1"), "{e}");
}

fn report_approved() -> qa::Report {
    let mut r = report(true, false);
    r.badge = source::Badge::Approved;
    r
}

#[test]
fn a_trim_backs_off_until_the_limiter_passes() {
    // Over the bar above 3.85 dB: 4.1 steps down to 3.8.
    assert_eq!(qa::backed_off(4.1, |t| Ok(t > 3.85)).unwrap(), 3.8);
    assert_eq!(qa::backed_off(4.1, |_| Ok(false)).unwrap(), 4.1);
    assert!(
        qa::backed_off(4.1, |_| Ok(true)).is_err(),
        "never past 6 dB"
    );
}
