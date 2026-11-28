// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use chimera_core::dsp::tape_engine::TapeModel;

fn src(slug: &str) -> Src {
    Src {
        slug: slug.into(),
        title: slug.to_uppercase(),
        author: "Chimera".into(),
        licence: "CC0 1.0".into(),
        url: Some("https://example.org/a?b&c".into()),
    }
}

#[test]
fn every_script_starts_neutral_and_runs_14_5_s() {
    for m in TapeModel::ALL {
        let s = script(m);
        assert_eq!(s.secs(), 14.5, "{m:?}");
        let (mut a, mut b) = (P::default(), P::default());
        s.apply(&mut a, 0.0);
        s.apply(&mut b, 1.9);
        for p in [a, b] {
            assert_eq!(p, P::default(), "{m:?}: not neutral before 2 s");
        }
        assert!(s.1.iter().all(|&t| (2.0..s.secs()).contains(&t)), "{m:?}");
    }
}

/// STRETCH's takes: 0.5×, 1× and 2× at 60 ms, then 0.5× at 10 and
/// 250 ms, each settled before its note-on.
#[test]
fn stretch_script_plays_its_takes() {
    use chimera_core::dsp::tape_engine::stretch::{d_time_s, time_speed};
    let s = script(TapeModel::Stretch);
    let want = [
        (0.5, 0.06),
        (1.0, 0.06),
        (2.0, 0.06),
        (0.5, 0.01),
        (0.5, 0.25),
    ];
    assert_eq!(s.1.len(), want.len());
    for (&t, (speed, d)) in s.1.iter().zip(want) {
        let mut p = P::default();
        s.apply(&mut p, t);
        assert!((time_speed(p.motion) - speed).abs() < 1e-4, "{t} s");
        assert!(
            (d_time_s(p.size) - d).abs() < 1e-4,
            "{t} s: {}",
            d_time_s(p.size)
        );
    }
}

#[test]
fn page_lists_every_track() {
    let (a, b) = (src("tx-bass"), src("choir"));
    let rows = [(TapeModel::Walk, &a), (TapeModel::Walk, &b)];
    let html = page(&rows);
    for s in ["tx-bass", "choir"] {
        for kind in ["dry", "wet"] {
            let f = format!("walk-{s}-{kind}.wav");
            assert!(html.contains(&f), "{f} missing");
        }
    }
    for act in ["play", "stop", "seek", "back", "fwd", "loop", "ab"] {
        let n = html.matches(&format!("data-act=\"{act}\"")).count();
        assert_eq!(n, rows.len(), "{act} per row");
    }
    assert!(
        html.contains("https://example.org/a?b&amp;c"),
        "links escaped"
    );
    assert_eq!(
        html.matches("rel=\"noopener noreferrer\"").count(),
        rows.len()
    );
}

#[test]
fn rows_page_escapes_and_parts_private() {
    let row = |t: &str, private: bool| Row {
        badge: None,
        facts: Vec::new(),
        title: t.into(),
        lines: vec![("A & B".into(), false), ("by ear".into(), true)],
        players: vec![Player {
            label: "LONG".into(),
            file: "renders/S9100002-long.wav".into(),
            info: "-11.0 LUFS".into(),
            flag: false,
        }],
        section: if private {
            Section::Private
        } else {
            Section::Sounds
        },
    };
    let html = rows_page("T", "I", &[row("<PAD>", false)]);
    assert!(html.contains("&lt;PAD&gt;") && html.contains("A &amp; B"));
    assert!(html.contains("src=\"renders/S9100002-long.wav\""));
    assert!(html.contains("<p class=\"flag\">by ear</p>"));
    assert!(html.contains(">SOUNDS<") && !html.contains("PRIVATE"));
    let html = rows_page("T", "I", &[row("A", false), row("P", true)]);
    assert!(html.contains("<section class=\"private\"><h2>PRIVATE</h2>"));
    assert_eq!(html.matches("<audio").count(), 2);
}

#[test]
fn only_http_links() {
    let mut s = src("x");
    s.url = Some("javascript:alert(1)".into());
    let html = page(&[(TapeModel::Walk, &s)]);
    assert!(!html.contains("href=\"javascript"), "plain text");
    s.url = Some("https://example.org/f".into());
    s.author.clear();
    let html = page(&[(TapeModel::Walk, &s)]);
    assert!(
        html.contains(">https://example.org/f</a>"),
        "the URL stands in"
    );
}

#[test]
fn credits_reads_and_refuses() {
    let ok = "# a\n\n[[source]]\nfile = \"A.wav\"\ntitle = \"T\"\nurl = \"https://e.org\"\n";
    let c = credits(ok).unwrap();
    assert_eq!((c[0].0.as_str(), c[0].1.slug.as_str()), ("A.wav", "a"));
    assert_eq!(c[0].1.title, "T");
    // A trailing comment is read past (`factory-sounds fmt` writes them).
    let commented = credits("[[source]]\nfile = \"A.wav\"  # x\n").unwrap();
    assert_eq!(commented[0].0, "A.wav");
    for bad in [
        "[[source]]\nfile = A.wav\n",
        "[[source]]\nfile = \"A.wav\" x\n",
        "file = \"A.wav\"\n",
        "[[source]]\nfile = \"A.wav\"\n[sources]\n",
        "[[source]]\ntitle = \"T\"\n",
    ] {
        assert!(credits(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn an_empty_wav_is_an_error() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut bytes = std::io::Cursor::new(Vec::new());
    hound::WavWriter::new(&mut bytes, spec)
        .unwrap()
        .finalize()
        .unwrap();
    let held = crate::import::tape::convert::read_wav(
        bytes.get_ref(),
        crate::import::tape::convert::Channel::Mix,
    )
    .map_err(|e| format!("{e:?}"))
    .and_then(|m| held_from(&m, 24_000));
    assert!(held.is_err(), "{held:?}");
}

fn sine(amp: f32) -> Vec<f32> {
    (0..48_000)
        .map(|i| amp * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin())
        .collect()
}

/// A band-limited saw at 110 Hz, harmonics to 0.35 × 48 kHz.
fn saw() -> Vec<f32> {
    (0..48_000)
        .map(|i| {
            (1..153)
                .map(|k| {
                    let w = std::f32::consts::TAU * 110.0 * k as f32 / 48_000.0;
                    0.3 * (w * i as f32).sin() / k as f32
                })
                .sum()
        })
        .collect()
}

/// A source under 64 frames at the held rate is refused, by name.
#[test]
fn a_too_short_source_is_an_error() {
    let m = |n: usize| Mono {
        rate: 24_000,
        samples: (0..n).map(|i| 0.5 * (i as f32 * 0.3).sin()).collect(),
        smpl: None,
    };
    let e = held_from(&m(63), 24_000).unwrap_err();
    assert!(e.contains("too short"), "{e}");
    assert!(held_from(&m(200), 24_000).is_ok());
}

#[test]
fn a_clean_saw_passes() {
    assert!(qa(&saw()).passes(), "{:?}", qa(&saw()));
}

#[test]
fn a_click_on_saw_and_noise_fails() {
    let mut s = 1u32;
    let mut x: Vec<f32> = saw()
        .into_iter()
        .map(|v| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            v + 0.04 * (s as f32 / u32::MAX as f32 - 0.5)
        })
        .collect();
    assert!(qa(&x).passes(), "{:?}", qa(&x));
    x[24_100] += 0.6;
    x[24_101] += 0.6;
    assert!(!qa(&x).passes(), "{:?}", qa(&x));
}

#[test]
fn a_small_click_on_a_sine_fails() {
    let mut x = sine(0.5);
    x[24_000] += 0.05;
    assert!(!qa(&x).passes(), "{:?}", qa(&x));
}

#[test]
fn silence_fails() {
    assert!(!qa(&vec![0.0; 48_000]).passes());
    assert!(!qa(&sine(1e-5)).passes(), "−100 dBFS");
}

/// 0.1 s of silence, then a bass at 0.8 starting at its peak (a fresh
/// take at START), under the engine's 1 ms smoothstep note-on ramp
/// (`ramp`) or none.
fn take(ramp: bool) -> Vec<f32> {
    let mut x = vec![0.0f32; 4_800];
    x.extend((0..43_200).map(|i| {
        let r = (i as f32 / 48.0).min(1.0);
        let g = if ramp { r * r * (3.0 - 2.0 * r) } else { 1.0 };
        g * 0.8 * (std::f32::consts::TAU * 65.4 * i as f32 / 48_000.0).cos()
    }));
    x
}

/// A take's onset from silence has no peers before it, so curvature
/// alone flags a declicked attack (private #385); told where takes start, the QA
/// judges an onset by its step against the material's own slope after
/// it.
#[test]
fn a_declicked_onset_passes_where_takes_start() {
    let x = take(true);
    assert!(!qa(&x).passes(), "{:?}", qa(&x));
    let q = qa_takes(&x, &[4_800]);
    assert!(q.passes(), "{q:?}");
}

#[test]
fn a_step_at_an_onset_fails() {
    let x = take(false);
    let q = qa_takes(&x, &[4_800]);
    assert!(!q.passes(), "{q:?}");
}

/// A sub's period, 30 Hz here, is past the old ±1024-sample reach (47
/// Hz): its edges, one a period, read as clicks (private #485). A train of the
/// same small bump every 1600 samples is a tone, not a click.
#[test]
fn a_low_periodic_edge_passes() {
    let x: Vec<f32> = (0..48_000)
        .map(|i| {
            let k = (i % 1_600) as f32;
            if k < 6.0 {
                0.25 * (1.0 - (std::f32::consts::TAU * k / 6.0).cos())
            } else {
                0.0
            }
        })
        .collect();
    assert!(qa(&x).passes(), "{:?}", qa(&x));
}

#[test]
fn qa_refuses_a_click() {
    let mut x: Vec<f32> = (0..48_000)
        .map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / 48_000.0).sin())
        .collect();
    assert!(qa(&x).passes(), "a clean sine passes: {:?}", qa(&x));
    x[24_000] += 0.3;
    assert!(!qa(&x).passes(), "{:?}", qa(&x));
}
