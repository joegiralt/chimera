// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ── the private build (spec § 3 `--private`, § 6) ──

/// A valid port Source; each bad test changes one line.
const PORT: &str = r#"[[sound]]
id = "S9100070"
name = "PORT ONE"
engine = "VA"
note = "A PORTED PAD"
demo = "poly"
plays = "long"
home = "C3"
FILTER.CUTOFF = "1200"
mod.ENV1 = "OUT.VCA +127"
phrase = "pad"
from = "tx81z 1a2b3c4d #12"
edits = "filter: 2040 instead of open"
"#;

fn port_with(n: usize, with: &str) -> String {
    PORT.lines()
        .enumerate()
        .map(|(i, l)| if i + 1 == n { with } else { l })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parse, check and the ports' walls, as `build::sounds` runs them.
fn port_run(text: &str) -> Result<Vec<source::Source>, String> {
    let s = source::parse(text, "port.toml")?;
    source::check(&s)?;
    source::ports(&s)?;
    Ok(s)
}

fn port_fails(text: &str, line: usize, what: &str) {
    let e = port_run(text).expect_err("a bad port must fail");
    assert!(
        e.contains(&format!("port.toml:{line}:")) && e.contains(what),
        "want port.toml:{line} naming {what}, got: {e}"
    );
}

/// An empty dir under the test target (never the real ports dir).
fn scratch_dir(name: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A ports dir holding `PORT`, and a public dir holding `BASE`.
fn port_dirs(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let d = scratch_dir(name);
    let (public, ports) = (d.join("public-sources"), d.join("ports"));
    std::fs::create_dir_all(&public).unwrap();
    std::fs::create_dir_all(&ports).unwrap();
    std::fs::write(public.join("va.toml"), BASE).unwrap();
    std::fs::write(ports.join("one.toml"), PORT).unwrap();
    (public, ports)
}

#[test]
fn private_requires_from_and_edits() {
    let s = port_run(PORT).unwrap();
    assert_eq!(
        s[0].from.as_ref().map(|(l, f)| (*l, f.bank, f.voice)),
        Some((12, 0x1a2b3c4d, 12))
    );
    port_fails(&port_with(12, "# no from"), 2, "from");
    port_fails(&port_with(13, "# no edits"), 2, "edits");
    for bad in [
        "from = \"tx81z 1a2b3c4 #12\"",
        "from = \"tx81z 1a2b3c4g #12\"",
        "from = \"tx81z 1a2b3c4d\"",
        "from = \"tx81z 1a2b3c4d #0\"",
        "from = \"tx81z 1a2b3c4d #33\"",
        "from = \"dx7 1a2b3c4d #12\"",
        "from = \"tx81z 1a2b3c4d #12 BRASS\"",
    ] {
        port_fails(&port_with(12, bad), 12, "from");
    }
    // A port is private: never approved, never a placeholder.
    port_fails(
        &format!("{PORT}approved = \"round 2 1A2B3C4D\"\n"),
        2,
        "approved",
    );
    port_fails(
        &format!("{PORT}status = \"placeholder\"\n"),
        2,
        "placeholder",
    );
    // Through the build: a port dir with a Source missing `edits` fails.
    let (public, ports) = port_dirs("private-requires");
    std::fs::write(ports.join("one.toml"), port_with(13, "# no edits")).unwrap();
    let root = scratch_dir("private-requires-out");
    let e = build::private(&public, &ports, &root, &STAMP, None).unwrap_err();
    assert!(e.contains("one.toml:2:") && e.contains("edits"), "{e}");
    assert!(!root.join("private").exists());
    // A port named as a public Sound is refused with the public one.
    std::fs::write(
        ports.join("one.toml"),
        PORT.replace("PORT ONE\"", "TEST PAD\""),
    )
    .unwrap();
    let e = build::private(&public, &ports, &root, &STAMP, None).unwrap_err();
    assert!(e.contains("TEST PAD") && e.contains("va.toml"), "{e}");
}

#[test]
fn private_edits_name_a_category() {
    for ok in [
        "edits = \"filter: 2040 instead of open\"",
        "edits = \"fx: a touch\"",
        "edits = \"LFO: slower\"",
        "edits = \"lfo: slower\"",
        "edits = \"envelope: longer release\"",
        "edits = \"effects: hall send\"",
        "edits = \"filter: 2040; lfo: slower; envelope: softer attack\"",
    ] {
        let s = port_run(&port_with(13, ok)).unwrap_or_else(|e| panic!("{ok}: {e}"));
        assert!(!s[0].edits.as_ref().unwrap().items.is_empty());
    }
    let s = port_run(&port_with(13, "edits = \"filter: 2040; lfo: slower\"")).unwrap();
    let e = s[0].edits.as_ref().unwrap();
    assert_eq!(
        e.items.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![source::Edit::Filter, source::Edit::Lfo]
    );
    assert_eq!(e.text, "filter: 2040; lfo: slower");
    for bad in [
        "edits = \"\"",
        "edits = \"warmer\"",
        "edits = \"texture: warmer\"",
        "edits = \"filter:\"",
        "edits = \"filter: 2040; \"",
        "edits = \"filter: 2040; tone: darker\"",
    ] {
        port_fails(&port_with(13, bad), 13, "edits");
    }
}

#[test]
fn private_edits_formant_is_a_category() {
    let s = port_run(&port_with(13, "edits = \"formant: ops 5-6 sing an A\"")).unwrap();
    assert_eq!(
        s[0].edits.as_ref().unwrap().items[0].0,
        source::Edit::Formant
    );
}

#[test]
fn private_id_must_be_in_port_range() {
    for id in ["S9100069", "S9100100", "S9100002"] {
        port_fails(&port_with(2, &format!("id = \"{id}\"")), 2, id);
    }
    for id in ["S9100070", "S9100099"] {
        port_run(&port_with(2, &format!("id = \"{id}\""))).unwrap();
    }
    // The public walls still stand: no `from`, no port id.
    assert!(run(PORT).unwrap_err().contains("from"));
}

/// Every file under `d`, relative, with its bytes.
fn tree(d: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![d.to_path_buf()];
    while let Some(p) = stack.pop() {
        for e in std::fs::read_dir(&p).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((
                    p.strip_prefix(d).unwrap().into(),
                    std::fs::read(&p).unwrap(),
                ));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn private_never_writes_public_dir() {
    let (public, ports) = port_dirs("private-out");
    let root = scratch_dir("private-out-root");
    let pubdir = root.join("public");
    std::fs::create_dir_all(pubdir.join("CHIMERA/SOUNDS")).unwrap();
    std::fs::write(pubdir.join("manifest.json"), "public").unwrap();
    std::fs::write(pubdir.join("CHIMERA/SOUNDS/S9100002.A"), "public").unwrap();
    let before = (tree(&pubdir), tree(&public), tree(&ports));
    let man = build::private(&public, &ports, &root, &STAMP, None).unwrap();
    assert_eq!(
        man.sounds.iter().map(|e| e.id.get()).collect::<Vec<_>>(),
        vec![9_100_070]
    );
    assert!(man.projects.is_empty());
    assert_eq!(
        before,
        (tree(&pubdir), tree(&public), tree(&ports)),
        "public/ and the Sources untouched"
    );
    let built = tree(&root.join("private"));
    let names: Vec<_> = built
        .iter()
        .map(|(p, _)| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["CHIMERA/SOUNDS/S9100070.A", "manifest.json"]);
    let mut root_entries: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    root_entries.sort();
    assert_eq!(root_entries, ["private", "public"]);
    // The built file is the port as a card file.
    let (files, _) = build::files(&port_run(PORT).unwrap(), &STAMP).unwrap();
    assert_eq!(built[0].1, files[0].1);
    // A rebuild empties private/ first.
    std::fs::write(root.join("private/CHIMERA/SOUNDS/S9100071.A"), "stale").unwrap();
    build::private(&public, &ports, &root, &STAMP, None).unwrap();
    assert!(!root.join("private/CHIMERA/SOUNDS/S9100071.A").exists());
    // A failed build leaves no old set to install.
    std::fs::write(ports.join("one.toml"), port_with(13, "# no edits")).unwrap();
    build::private(&public, &ports, &root, &STAMP, None).unwrap_err();
    assert!(!root.join("private").exists());
    assert!(root.join("public/manifest.json").is_file());
}

#[test]
fn private_missing_ports_dir_names_the_var() {
    // Unset, every private default is under the one private ledger.
    let private = build::private_ledger();
    assert_eq!(build::ports_dir(None), private.join("ports"));
    assert_eq!(build::banks_dir(None), private.join("banks"));
    assert_eq!(build::private_qa_ledger(), private.join("qa"));
    assert_eq!(
        build::ports_dir(Some("/x/ports".into())),
        std::path::Path::new("/x/ports")
    );
    // A ports dir that is not there names the variable.
    let missing = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-such-ports");
    let _ = std::fs::remove_dir_all(&missing);
    let e = build::ports(&missing).unwrap_err();
    assert!(
        e.contains("CHIMERA_TX_PORTS") && e.contains("no-such-ports"),
        "{e}"
    );
    let empty = scratch_dir("empty-ports");
    let e = build::ports(&empty).unwrap_err();
    assert!(
        e.contains("CHIMERA_TX_PORTS") && e.contains("empty-ports"),
        "{e}"
    );
    // The CLI, before it writes anything.
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_factory-sounds"))
        .arg("--private")
        .env("CHIMERA_TX_PORTS", &missing)
        .output()
        .unwrap();
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("CHIMERA_TX_PORTS") && err.contains("no-such-ports"),
        "{err}"
    );
}

/// `PORT_IDS`' WAVs in `renders/` under `ledger`.
fn port_wavs(ledger: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(ledger.join("renders"))
        .map(|d| {
            d.filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|n| {
                    n.get(1..8)
                        .and_then(|id| id.parse::<u32>().ok())
                        .is_some_and(|id| chimera_desktop::privacy::PORT_IDS.contains(&id))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn private_qa_stays_in_its_ledger() {
    let (public, ports) = port_dirs("private-qa");
    // Levelled, so both pass and render.
    for (p, f) in [(&public, "va.toml"), (&ports, "one.toml")] {
        let text = std::fs::read_to_string(p.join(f)).unwrap();
        let all = source::parse(&text, f).unwrap();
        std::fs::write(p.join(f), qa::levelled(&text, &all).unwrap()).unwrap();
    }
    let pub_ledger = scratch_ledger("private-qa-public");
    let priv_ledger = scratch_ledger("private-qa-private");
    // A port's render left in the public ledger by an older run.
    std::fs::create_dir_all(pub_ledger.join("renders")).unwrap();
    std::fs::write(pub_ledger.join("renders/S9100070-long.wav"), b"old").unwrap();
    // A port whose edits its bank refutes fails before anything renders.
    let e = run::qa(&run::Qa {
        dir: &public,
        ledger: pub_ledger.clone(),
        private: Some(run::Private {
            ports: &ports,
            ledger: priv_ledger.clone(),
            edits: &Edits(Err("one.toml:13: edits names filter".into())),
        }),
        wav: true,
        baseline: None,
    })
    .unwrap_err();
    assert!(e.contains("edits names filter"), "{e}");
    assert!(!priv_ledger.join("report.txt").exists());
    let r = run::qa(&run::Qa {
        dir: &public,
        ledger: pub_ledger.clone(),
        private: Some(run::Private {
            ports: &ports,
            ledger: priv_ledger.clone(),
            edits: &Edits(Ok(())),
        }),
        wav: true,
        baseline: None,
    });
    // The public ledger: never a port.
    assert_eq!(port_wavs(&pub_ledger), Vec::<String>::new());
    for f in ["listening.html", "report.txt"] {
        let t = std::fs::read_to_string(pub_ledger.join(f)).unwrap();
        assert!(
            !t.contains("PRIVATE") && !t.contains("PORT ONE") && !t.contains("S9100070"),
            "{f}: {t}"
        );
        assert!(t.contains("TEST PAD"), "{f}: {t}");
    }
    // The private ledger: the ports, under PRIVATE, and nothing public.
    let page = std::fs::read_to_string(priv_ledger.join("listening.html")).unwrap();
    let txt = std::fs::read_to_string(priv_ledger.join("report.txt")).unwrap();
    assert!(txt.contains("S9100070 PORT ONE  PRIVATE  PASS"), "{txt}");
    assert!(!txt.contains("TEST PAD") && !page.contains("TEST PAD"));
    let at = page.find("<h2>PRIVATE</h2>").expect("a PRIVATE section");
    assert!(page[at..].contains("PORT ONE"));
    assert!(page.contains("edits: filter: 2040 instead of open"));
    assert!(!page.contains("not verified"));
    assert!(!port_wavs(&priv_ledger).is_empty());
    r.unwrap();
}

/// An `EditsCheck` answering `self.0` for every port.
struct Edits(Result<(), String>);

impl build::EditsCheck for Edits {
    fn verify(&self, _: &source::Source) -> Result<(), String> {
        self.0.clone()
    }
}

/// `qa --private` never writes into the published ledger: a private
/// ledger that is it, inside it, or a link into it is refused before
/// anything is read or rendered.
#[test]
fn the_private_ledger_is_never_the_published_one() {
    let (public, ports) = port_dirs("private-guard");
    let pub_ledger = scratch_ledger("private-guard-public");
    std::fs::create_dir_all(&pub_ledger).unwrap();
    let link = scratch_ledger("private-guard-link");
    std::os::unix::fs::symlink(&pub_ledger, &link).unwrap();
    for bad in [
        pub_ledger.clone(),
        pub_ledger.join("qa"),
        link.clone(),
        link.join("qa"),
    ] {
        let e = run::qa(&run::Qa {
            dir: &public,
            ledger: pub_ledger.clone(),
            private: Some(run::Private {
                ports: &ports,
                ledger: bad.clone(),
                edits: &Edits(Ok(())),
            }),
            wav: true,
            baseline: None,
        })
        .unwrap_err();
        assert!(e.contains("published"), "{}: {e}", bad.display());
        assert!(!pub_ledger.join("report.txt").exists(), "nothing written");
    }
    let _ = std::fs::remove_file(&link);
}
