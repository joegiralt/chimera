// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---- describe ----

#[test]
fn describe_walks_every_engine() {
    for e in EngineType::ALL {
        let mut f = Fake::new();
        let n = ed_pages(e);
        assert!(n > 0, "{e:?}");
        let texts = page_texts(&mut f, e);
        for (i, t) in texts.iter().enumerate() {
            assert!(t.starts_with(&format!("page {i} ")), "{e:?}: {t}");
            assert!(t.lines().next().unwrap().ends_with(&format!(" of {n}")));
            assert!(t.ends_with("\nOK\n"), "{t}");
            assert!(t.len() < ANSWER_BYTES_MAX, "{e:?} page {i}: {} B", t.len());
        }
        let past = ask(
            &mut f,
            &format!("ed describe {} {n}\n", e.disk_ident_for_test()),
        );
        assert!(past.starts_with("ERR ed describe "), "{past}");
        let label = |t: &String| {
            t.lines()
                .next()
                .unwrap()
                .split(' ')
                .nth(2)
                .unwrap()
                .to_string()
        };
        let labels: Vec<String> = texts.iter().map(label).collect();
        let on = |p: u8| {
            labels
                .iter()
                .filter(|l| l.starts_with(&format!("PAD{p}_")))
                .count()
        };
        if e == EngineType::Drum {
            let per = on(1);
            assert!(per >= 10, "{labels:?}");
            for p in 1..=12 {
                assert_eq!(on(p), per, "pad {p}");
            }
            assert!(labels.contains(&"PAD12_KIT".to_string()), "{labels:?}");
            assert!(labels.contains(&"MTX".to_string()), "{labels:?}");
        } else {
            assert_eq!(on(1), 0, "{e:?}");
            let chain = PartChain::base(e).def();
            let flat: usize = chain.blocks.iter().map(|b| 1 + b.sub_pages.len()).sum();
            let extra = usize::from(e == EngineType::Algo);
            assert_eq!(usize::from(n), flat + extra, "{e:?}");
        }
    }
}

#[test]
fn every_engine_variant_is_a_panel() {
    let has = |e: EngineType, head: &str| {
        let mut f = Fake::new();
        page_texts(&mut f, e)
            .join("")
            .contains(&format!("panel {head}\n"))
    };
    let modal = {
        let mut f = Fake::new();
        page_texts(&mut f, EngineType::Modal).join("")
    };
    for m in MODELS {
        let v = modal_variant(m);
        assert!(!v.contains(' ') && v != "-", "{m:?}");
        assert!(modal.contains(&format!("panel RESONATOR {v}\n")), "{m:?}");
    }
    for t in TapeMachine::ALL {
        let v = tape_variant(t);
        assert!(!v.contains(' ') && v != "-", "{t:?}");
        assert!(has(EngineType::Tape, &format!("MACHINE {v}")), "{t:?}");
    }
    let drum = {
        let mut f = Fake::new();
        page_texts(&mut f, EngineType::Drum).join("")
    };
    for m in PadMachine::ALL {
        let v = machine_variant(m).replace(' ', "-");
        assert!(v != "-", "{m:?}");
        assert!(drum.contains(&format!("panel PAD7_MCH {v}\n")), "{m:?}");
    }
    for k in FilterKind::BUILT {
        assert!(
            drum.contains(&format!("panel PAD7_FLT {}\n", filter_variant(k))),
            "{k:?}"
        );
    }
    for r in 1..=4 {
        assert!(drum.contains(&format!("panel PAD7_RT{r} -\n")), "{r}");
    }
    // A panel line is three words: the variant is one token.
    for e in EngineType::ALL {
        let mut f = Fake::new();
        for l in page_texts(&mut f, e)
            .join("")
            .lines()
            .filter(|l| l.starts_with("panel "))
        {
            assert_eq!(l.split(' ').count(), 3, "{l}");
        }
    }
    // DRUM has no Part filter panel: the pad's is FLT's.
    assert!(!drum.contains("panel FILTER "));
    // TAPE's SOURCE is read-only: a `source` line, never a param.
    let mut f = Fake::new();
    assert!(
        page_texts(&mut f, EngineType::Tape)
            .join("")
            .contains("source \"SOURCE\"\n")
    );
}

/// DELAY's note is a place in its list, stored `i / 10` (ADR 0302): a
/// stepped param, so a number between two notes lands on one, on the box
/// and from `ed set` alike (private #1055, ADR 0306).
/// SYNC's: without ORBIT there is none (private #367).
#[cfg(feature = "orbit")]
#[test]
fn the_delays_note_is_stored_on_a_note() {
    let mut f = fake(EngineType::Algo);
    set(&mut f, "DELAY.NOTE", "0.55");
    let (stored, _) = get(&mut f, "DELAY.NOTE");
    assert!((stored - 0.6).abs() < 1e-6, "{stored}");
}

/// A param line's kind is its spec's: a named one (`choice`, `toggle`)
/// picks by name; else `cont` a `ParamKind::Continuous`, `stepped` one
/// `quantize` rounds to its step (`Stepped`, `Enum`). The editor snaps
/// only a stepped one (private #1055).
#[test]
fn every_param_line_says_its_specs_kind() {
    use chimera_core::console::ed_schema_pages;
    use chimera_engine::block::ParamKind;
    let mut f = Fake::new();
    let mut schemas = vec![Schema::Mixer, Schema::Settings, Schema::Map, Schema::Orbit];
    for e in EngineType::ALL {
        schemas.extend([Schema::Engine(e), Schema::Matrix(e)]);
    }
    let mut texts = Vec::new();
    for sc in schemas {
        let mut t = String::new();
        sc.write(&mut t).unwrap();
        texts.extend(
            (0..ed_schema_pages(sc)).map(|n| ask(&mut f, &format!("ed describe {t} {n}\n"))),
        );
    }
    let mut stepped = 0;
    for p in params(&texts) {
        let a = EdAddr::parse(p[1].as_bytes()).unwrap();
        let named = ["choice", "toggle"].contains(&p[3].as_str());
        let want = match (named, a.param().spec().unwrap().kind) {
            (true, _) => p[3].as_str(),
            (false, ParamKind::Continuous) => "cont",
            (false, ParamKind::Stepped | ParamKind::Enum) => "stepped",
        };
        assert_eq!(p[3], want, "{p:?}");
        stepped += usize::from(p[3] == "stepped");
    }
    assert!(stepped > 0);
    println!("{} param lines, {stepped} stepped", params(&texts).len());
}

/// Described numbers are the stored bits, as `ed get`'s values are
/// (chimera#7): seven places put TAPE XFADE's 1/256 step 107 ulps high, so
/// 128 of the editor's steps passed its 0.5 top.
#[test]
fn a_described_step_is_its_bits() {
    let mut fake = Fake::new();
    let xfade: Vec<_> = params(&page_texts(&mut fake, EngineType::Tape))
        .into_iter()
        .filter(|line| line[1] == "TAPE_ENG.XFADE")
        .collect();
    assert!(!xfade.is_empty());
    for line in xfade {
        let [max, step]: [f32; 2] = [&line[6], &line[7]].map(|text| text.parse().unwrap());
        assert_eq!(step, 1.0 / 256.0, "{line:?}");
        assert_eq!(step * 128.0, max, "{line:?}");
    }
}

#[test]
fn every_param_line_says_its_scale() {
    let mut oct = 0;
    for e in EngineType::ALL {
        let mut f = Fake::new();
        for p in params(&page_texts(&mut f, e)) {
            // param <addr> "<label>" <kind> <scale> <min> <max> <step> <default> <flags>
            assert_eq!(p.len(), 10, "{p:?}");
            let a = EdAddr::parse(p[1].as_bytes()).unwrap();
            let want = match a.param().spec().unwrap().scale {
                Scale::Linear => "lin",
                Scale::Octaves => "oct",
            };
            assert_eq!(p[4], want, "{p:?}");
            // The flags are the box's own rules (ADR 0289).
            let m = Mappable::new(a.param()).is_some();
            let d = a.param().modulatable();
            let flags = match (m, d) {
                (true, true) => "md",
                (true, false) => "m",
                (false, true) => "d",
                (false, false) => "-",
            };
            assert_eq!(p[9], flags, "{p:?}");
            assert!(
                ["cont", "stepped", "choice", "toggle"].contains(&p[3].as_str()),
                "{p:?}"
            );
            oct += usize::from(want == "oct");
        }
    }
    assert!(oct > 0);
}

#[test]
fn engine_fixtures() {
    for e in OTHERS {
        let mut f = Fake::new();
        let text = page_texts(&mut f, e).join("");
        let name = e.disk_ident_for_test().to_lowercase();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/editor/{name}-schema.txt"));
        if std::env::var_os("BLESS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            on_disk == text,
            "the schema changed: BLESS=1 rewrites {}",
            path.display()
        );
    }
}
