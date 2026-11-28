// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---- Sends (ADR 0123) and ENV 1's attack ----

/// RMS of `x[a..b]`.
fn rms(x: &[f32], a: usize, b: usize) -> f32 {
    (x[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt()
}

#[test]
fn sends_parse_by_frozen_idents() {
    let t = format!("{BASE}OUT.SEND1 = \"0.5\"\nOUT.SEND2 = \"0.25\"\nOUT.SEND3 = \"1\"\n");
    let s = run(&t).unwrap();
    let snd = source::to_sound(&s[0]).unwrap();
    assert_eq!(snd.params.out.sends, [0.5, 0.25, 1.0].map(SendLevel::new));
}

#[test]
fn listening_renders_are_wet_and_gates_dry() {
    let wet_src = &source::parse(&format!("{BASE}OUT.SEND1 = \"0.8\"\n"), "w.toml").unwrap()[0];
    let dry_src = &source::parse(BASE, "d.toml").unwrap()[0];
    // The listening render plays the Sound's sends through NEW's FX bus.
    let wet = render::render(wet_src, Script::Long).unwrap();
    assert!(
        wet != render::dry(wet_src, Script::Long).unwrap(),
        "CHORUS is heard"
    );
    assert!(
        render::dry(wet_src, Script::Long).unwrap()
            == render::render(dry_src, Script::Long).unwrap(),
        "dry is the Sound with its sends at 0"
    );
    // The gates measure dry: the same values as the Sound without sends.
    let (gw, gd) = (qa::gates(wet_src).unwrap(), qa::gates(dry_src).unwrap());
    assert_eq!(gw.gates, gd.gates);
    // The page marks the wet render.
    assert_eq!(gw.renders[0].with, ["CHORUS"]);
    assert!(gd.renders[0].with.is_empty());
    // On the page whatever this unlevelled Sound's loudness reads.
    let mut gw = gw;
    gw.gates.retain(|g| g.verdict != Verdict::Fail);
    let page = page::page(&[gw], &[], &[], &[]);
    assert!(page.contains("LONG WITH CHORUS"), "full words");
    let all = &source::parse(
        &format!("{BASE}OUT.SEND1 = \"0.1\"\nOUT.SEND2 = \"0.1\"\nOUT.SEND3 = \"0.1\"\n"),
        "a.toml",
    )
    .unwrap()[0];
    assert_eq!(
        qa::gates(all).unwrap().renders[0].with,
        ["CHORUS", "DELAY", "REVERB"]
    );
}

/// The VA author's report, "ENV1.ATK had no effect": a Source starts from
/// `Sound::neutral`, which routes nothing into the VCA (INIT routes ENV 1
/// at +127). With only VEL → VCA the VCA's gain is VEL's, flat while the
/// key is held, so ENV 1 shapes nothing; with ENV 1 → VCA its attack does.
#[test]
fn env1_attack_shapes_the_level_only_through_a_vca_route() {
    let early = |extra: &str| {
        let bare = BASE.replace("mod.ENV1 = \"OUT.VCA +127\"\n", "");
        let s = &source::parse(&format!("{bare}{extra}"), "e.toml").unwrap()[0];
        let x = render::dry(s, Script::Long).unwrap();
        rms(&x, 2_400, 14_400) // 50-300 ms
    };
    let vel = "mod.VEL = \"OUT.VCA +40\"\n";
    assert_eq!(
        early(vel),
        early(&format!("{vel}ENV1.ATK = \"0.9\"\n")),
        "no route: no effect"
    );
    let env = "mod.ENV1 = \"OUT.VCA +127\"\n";
    let (fast, slow) = (early(env), early(&format!("{env}ENV1.ATK = \"0.9\"\n")));
    assert!(
        slow < fast * 0.25,
        "routed: a 4 s attack is quieter early ({slow} vs {fast})"
    );
}

#[test]
fn va_without_vca_envelope_fails() {
    // Drop the VCA envelope (line 12): the id line is named.
    let none: String = BASE
        .lines()
        .filter(|l| !l.starts_with("mod.ENV1"))
        .collect::<Vec<_>>()
        .join("\n");
    fails(&none, 2, "OUT.VCA");
    // Velocity alone on the VCA is still organ-gated; a zero amount fails
    // at its own line.
    fails(
        &none.replace("trim = \"0\"", "mod.VEL = \"OUT.VCA +40\""),
        2,
        "OUT.VCA",
    );
    fails(
        &base_with(12, r#"mod.ENV1 = "OUT.VCA +0""#),
        12,
        "OUT.VCA +0",
    );
}

#[test]
fn va_with_vca_envelope_passes_and_others_are_exempt() {
    run(BASE).unwrap();
    run(&base_with(12, r#"mod.ENV2 = "OUT.VCA +90""#)).unwrap();
    // ALGO and MODAL own their amplitude; a placeholder is not built.
    let no_env = |extra: &str| {
        BASE.lines()
            .filter(|l| !l.starts_with("mod.ENV1"))
            .chain(std::iter::once(extra))
            .collect::<Vec<_>>()
            .join("\n")
    };
    run(&no_env("").replace("engine = \"VA\"", "engine = \"ALGO\"")).unwrap();
    run(&no_env("").replace("engine = \"VA\"", "engine = \"MODAL\"")).unwrap();
    run(&no_env("status = \"placeholder\"")).unwrap();
}

/// `fmt --level` centres and trim-checks the dry Sound, as the gates
/// measure it: sends change nothing.
#[test]
fn level_lufs_is_dry() {
    let wet = &source::parse(&format!("{BASE}OUT.SEND3 = \"1\"\n"), "w.toml").unwrap()[0];
    let dry = &source::parse(BASE, "d.toml").unwrap()[0];
    assert_eq!(qa::level_lufs(wet).unwrap(), qa::level_lufs(dry).unwrap());
}

/// DC is judged against the signal over the held part, per channel: a
/// quieter Sound, or more tail silence, never hides it.
#[test]
fn dc_gate_is_relative_per_channel_over_the_held_part() {
    let n = 48_000;
    let s = sine(220.0, 0.3, 1.0);
    let clean = stereo(&s, &s);
    assert_eq!(measure::dc(&clean, 0, n).1, Verdict::Pass);
    // 5 % of the RMS (-26 dB) on the left only.
    let off = 0.05 * 0.3 / 2f32.sqrt();
    let left: Vec<f32> = s.iter().map(|v| v + off).collect();
    let bad = stereo(&left, &s);
    let (v, verdict) = measure::dc(&bad, 0, n);
    assert_eq!(verdict, Verdict::Fail, "{v:.1} dB");
    assert!((v + 26.0).abs() < 0.5, "{v:.1}");
    // Turned down 40 dB: the same verdict (the old absolute -60 dBFS passed it).
    let quiet: Vec<f32> = bad.iter().map(|v| v * 0.01).collect();
    assert_eq!(measure::dc(&quiet, 0, n).1, Verdict::Fail);
    // Ten seconds of silence after it: judged over the held part only.
    let mut long = bad.clone();
    long.resize(bad.len() + 2 * 480_000, 0.0);
    assert_eq!(measure::dc(&long, 0, n).1, Verdict::Fail);
    // Under the bar passes.
    let ok: Vec<f32> = s.iter().map(|v| v + 0.1 * off).collect();
    assert_eq!(measure::dc(&stereo(&ok, &s), 0, n).1, Verdict::Pass);
}

#[test]
fn listening_page_is_stereo_and_honest() {
    let d = scratch_ledger("ledger-stereo");
    let mut r = report(true, false);
    r.gates.push(Gate {
        check: Check::Tail,
        value: -240.0,
        verdict: Verdict::Pass,
    });
    // A wet render the limiter worked past the single-note bar.
    r.renders.push(qa::Render {
        audition: Audition::Script(Script::Texture),
        stereo: stereo(&sine(220.0, 0.2, 0.5), &sine(220.0, 0.2, 0.5)),
        lufs: -10.0,
        peak_dbfs: [-3.0, -3.5],
        with: vec!["REVERB"],
        limited_db: Some(2.4),
        voices: 1,
    });
    assert!(page::write(&d, &[r], &[], &[], &[], true).unwrap());
    let w = hound::WavReader::open(d.join("renders/S9100002-long.wav")).unwrap();
    assert_eq!(w.spec().channels, 2, "the listening WAVs keep their width");
    assert_eq!(w.len(), 2 * 24_000);
    let page = std::fs::read_to_string(d.join("listening.html")).unwrap();
    assert!(page.contains("peak L -14.0 · R -20.0 dBFS"), "per channel");
    assert!(page.contains("level (1 s, dry) -11.0 LUFS"));
    assert!(page.contains("long (dry) -12.3 LUFS"));
    assert!(page.contains("TEXTURE WITH REVERB"));
    assert!(page.contains("limiter 2.4 dB, over the 1 dB bar"), "{page}");
    assert!(page.contains("class=\"flag\""), "flagged visibly");
    assert!(page.contains("or is marked for your ear"), "honest intro");
    assert!(!page.contains("Every gate passed,"));
    let txt = std::fs::read_to_string(d.join("report.txt")).unwrap();
    assert!(txt.contains("silent") && !txt.contains("-240"), "{txt}");
}

/// A short low note: a partial cycle is not an offset, a real one is.
#[test]
fn held_dc_reads_whole_cycles_of_each_note() {
    let hit = phrase::Hit {
        on: 0.0,
        off: 0.08,
        note: 36,
        vel: 100,
    };
    // The render is a block late (the limiter's lookahead).
    let note = |dc: f32| {
        let mut x = vec![0.0; 64];
        x.extend(sine(hz(60) * 1.07, 0.3, 0.08).iter().map(|v| v + dc));
        x.resize(48_000, 0.0);
        stereo(&x, &x)
    };
    let clean = note(0.0);
    let span = &clean
        .iter()
        .step_by(2)
        .skip(64)
        .take(3_840)
        .copied()
        .collect::<Vec<f32>>();
    let mean = span.iter().sum::<f32>() / 3_840.0;
    assert!(
        20.0 * (mean.abs() / (0.3 / 2f32.sqrt())).log10() > -40.0,
        "the plain mean is fooled"
    );
    let (v, verdict) = measure::held_dc(&clean, &[hit]);
    assert_eq!(verdict, Verdict::Pass, "{v:.1} dB");
    let (v, verdict) = measure::held_dc(&note(0.05 * 0.3 / 2f32.sqrt()), &[hit]);
    assert_eq!(verdict, Verdict::Fail, "{v:.1} dB");
}
