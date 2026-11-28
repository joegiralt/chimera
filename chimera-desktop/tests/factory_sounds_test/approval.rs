// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn approval_binds_to_the_sounds_crc() {
    use source::{Badge, Round, Status};
    let crc = source::approval_crc(&run(BASE).unwrap()[0]).unwrap();
    let line = format!("approved = \"round 2 {crc:08X}\"\n");
    let ok = &run(&format!("{BASE}{line}")).unwrap()[0];
    assert_eq!(
        ok.status,
        Status::Approved {
            round: Round(2),
            crc
        }
    );
    assert_eq!(
        source::approval_crc(ok).unwrap(),
        crc,
        "approved adds nothing to the Sound"
    );
    assert_eq!((ok.badge(crc), ok.changed(crc)), (Badge::Approved, None));

    // One param edited since: still builds, demoted to NEW and flagged.
    let edited = format!("{BASE}{line}").replace("\"1200\"", "\"1300\"");
    let ed = &run(&edited).unwrap()[0];
    let now = source::approval_crc(ed).unwrap();
    assert_ne!(now, crc);
    assert_eq!(
        (ed.badge(now), ed.changed(now)),
        (Badge::New, Some(Round(2)))
    );
    let mut r = qa::gates(ed).unwrap();
    assert_eq!((r.badge, r.changed), (Badge::New, Some(Round(2))));
    // BASE is not levelled: only a passing Sound is paged.
    r.gates.retain(|g| g.verdict != Verdict::Fail);
    let page = page::page(std::slice::from_ref(&r), &[], &[], &[]);
    assert!(
        page.contains("class=\"flag\">CHANGED SINCE ROUND 2: re-listen"),
        "{page}"
    );
    assert!(
        page.contains(">NEW<") && !page.contains(">APPROVED<"),
        "{page}"
    );
    let txt = page::report_text(&[r], &[]);
    assert!(
        txt.contains("S9100002 TEST PAD") && txt.contains("CHANGED SINCE ROUND 2: re-listen"),
        "{txt}"
    );

    // What was heard is bound too: the demo mode, home note,
    // scripts and phrase each demote it alone.
    for (from, to) in [
        ("demo = \"poly\"", "demo = \"mono\""),
        ("home = \"C3\"", "home = \"C2\""),
        ("plays = \"long texture\"", "plays = \"long\""),
        ("phrase = \"pad\"", "phrase = \"lead\""),
    ] {
        let s = &run(&format!("{BASE}{line}").replace(from, to)).unwrap()[0];
        assert_eq!(source::crc(s).unwrap(), source::crc(ok).unwrap(), "{to}");
        let now = source::approval_crc(s).unwrap();
        assert_eq!(
            (s.badge(now), s.changed(now)),
            (Badge::New, Some(Round(2))),
            "{to}"
        );
    }

    // The manifest records the Sound's own sound_crc.
    let (_, man) = build::files(std::slice::from_ref(ok), &STAMP).unwrap();
    let sound = source::crc(ok).unwrap();
    assert_eq!(man.sounds[0].sound, sound);
    assert!(man.json().contains(&format!("\"sound\": \"{sound:08X}\"")));

    // A bad format fails at its line.
    for bad in [
        "".to_string(),
        "round 2".into(),
        "round 2 1a2b3c4d".into(),
        "round 2 1A2B3C4".into(),
        "round 2 1A2B3C4D5".into(),
        "round 2 1A2B3C4G".into(),
        "2 1A2B3C4D".into(),
        "round two 1A2B3C4D".into(),
        "round +2 1A2B3C4D".into(),
        "round 0 1A2B3C4D".into(),
    ] {
        fails(&format!("{BASE}approved = \"{bad}\"\n"), 14, "approved");
    }
}

#[test]
fn manifest_crc_is_each_files_trailer() {
    let two = format!(
        "{BASE}\n{}",
        BASE.replace("S9100002", "S9100003")
            .replace("TEST PAD\"", "TEST TWO\"")
            .replace("\"1200\"", "\"900\"")
    );
    let s = run(&two).unwrap();
    let (files, man) = build::files(&s, &STAMP).unwrap();
    for (f, e) in files.iter().zip(&man.sounds) {
        let t = &f.1[f.1.len() - 4..];
        assert_eq!(e.crc, u32::from_le_bytes(t.try_into().unwrap()), "{}", f.0);
    }
    assert_ne!(man.sounds[0].crc, man.sounds[1].crc);
}

#[test]
fn ledger_never_tmp() {
    let tmp = std::env::temp_dir();
    for bad in [
        "/tmp/showcase".into(),
        // A session scratch dir under /tmp, however deep.
        "/tmp/scratch/session/ledger".into(),
        tmp.join("ledger"),
        "/srv/../tmp/x".into(),
        "relative/ledger".into(),
    ] {
        let p: std::path::PathBuf = bad;
        assert!(page::checked_ledger(&p).is_err(), "{}", p.display());
    }
    let ok = "/srv/ledgers/showcase";
    assert_eq!(
        page::checked_ledger(ok.as_ref()).unwrap(),
        std::path::PathBuf::from(ok)
    );
    // `write` refuses one too.
    assert!(page::write("/tmp/showcase-qa".as_ref(), &[], &[], &[], &[], false).is_err());
}

#[test]
fn fmt_level_writes_trim() {
    let s = source::parse(BASE, "b.toml").unwrap();
    // 1.5 dB under the reference: +1.5 dB on top of the written 0.
    let t = qa::level_trim(&s[0], -12.5).unwrap();
    assert!((t - 1.5).abs() < 0.05, "{t}");
    let out = source::set_trims(BASE, &[(&s[0], t)]);
    assert!(out.contains("trim = \"1.5\""), "{out}");
    assert_eq!(source::parse(&out, "b.toml").unwrap()[0].trim, 1.5);
    // No trim line yet: one is added inside the table.
    let bare = BASE.replace("trim = \"0\"\n", "");
    let b = source::parse(&bare, "b.toml").unwrap();
    let two = format!(
        "{bare}\n{}",
        bare.replace("S9100002", "S9100003")
            .replace("TEST PAD", "TEST TWO")
    );
    let both = source::parse(&two, "b.toml").unwrap();
    let out = source::set_trims(&two, &[(&both[0], -1.5), (&both[1], 0.5)]);
    let got = source::parse(&out, "b.toml").unwrap();
    assert_eq!((got[0].trim, got[1].trim), (-1.5, 0.5), "{out}");
    assert_eq!(b[0].trim_line, 0);
    // A trim that rounds to nothing is written 0.0, never -0.0.
    assert_eq!(
        format!("{:.1}", qa::level_trim(&s[0], -10.98).unwrap()),
        "0.0"
    );
    // Past OUT LEVEL's range: fails naming the Source's line, never clips.
    let e = qa::level_trim(&s[0], -30.0).unwrap_err();
    assert!(e.contains("b.toml:11:") && e.contains("OUT LEVEL"), "{e}");
}

#[test]
fn gates_render_through_the_instrument() {
    let s = &source::parse(BASE, "g.toml").unwrap()[0];
    let long = render::render(s, Script::Long).unwrap();
    assert_eq!(long.len(), 4 * 48_000, "48 kHz, the script's length");
    assert!(long.iter().all(|v| v.is_finite()));
    assert!(
        long.iter().fold(0f32, |m, v| m.max(v.abs())) > 0.01,
        "it sounds"
    );
    let r = qa::gates(s).unwrap();
    let heard: Vec<Audition> = r.renders.iter().map(|x| x.audition).collect();
    assert_eq!(
        heard,
        [
            Audition::Phrase(Phrase::Pad),
            Audition::Script(Script::Long),
            Audition::Script(Script::Texture)
        ],
        "the phrase first"
    );
    let phrase = &r.renders[0];
    assert_eq!(
        phrase.stereo.len(),
        2 * (11 * 48_000),
        "8 s of phrase + 3 s"
    );
    assert!(phrase.limited_db.is_some(), "its limiter always shown");
    let has = |c: Check| r.gates.iter().any(|g| g.check == c);
    assert!(has(Check::Loudness) && has(Check::Tail) && has(Check::Limiter(None)));
    assert!(has(Check::Clicks(Script::Texture)) && has(Check::Limiter(Some(Script::Texture))));
    assert!(
        has(Check::Aliasing(84)) && has(Check::Aliasing(96)),
        "VA is harmonic"
    );
    assert!(
        has(Check::Dc(100)) && has(Check::Dc(127)),
        "DC on the held note"
    );
    assert!(
        has(Check::Finite(Phrase::Pad)),
        "a NaN phrase fails the run"
    );
    assert!(!has(Check::Tap), "no tap routes");
}
