// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---- part ----

#[test]
fn part_follows_as_its_key_does() {
    let mut f = Fake::new();
    screen::init_part_engine(&mut f.ui, P2, EngineType::Va);
    let mut keyed = Fake::new();
    screen::init_part_engine(&mut keyed.ui, P2, EngineType::Va);
    feed(&mut keyed.ui, Input::press(ButtonId::B2));
    let (_, m) = since(&mut f, 0);
    assert_eq!(ask(&mut f, "ed part 2\n"), "OK\n");
    // Queued: the UI pass moves it.
    assert_eq!(f.ui.active_part, P1);
    apply(&mut f);
    assert_eq!(f.ui.active_part, P2);
    assert_eq!(f.ui.location(), keyed.ui.location());
    let (lines, m) = since(&mut f, m);
    assert_eq!(lines[0], "part 2 VA");
    assert!(lines.iter().any(|l| l.starts_with("val VA.")), "{lines:?}");
    assert_eq!(ask(&mut f, "ed part 1\n"), "OK\n");
    apply(&mut f);
    let (lines, _) = since(&mut f, m);
    assert_eq!(lines[0], "part 1 ALGO");
    assert!(vals(&lines).len() > 100, "{}", lines.len());
}

#[test]
fn part_already_followed_stays_put() {
    // Its key would flip pages and mixer; `ed part` is the editor's
    // "follow", so asking again changes nothing.
    let mut f = Fake::new();
    let at = f.ui.location();
    assert_eq!(ask(&mut f, "ed part 1\n"), "OK\n");
    apply(&mut f);
    assert_eq!(f.ui.location(), at);
}

#[test]
fn part_out_of_range_is_refused() {
    let mut f = Fake::new();
    let max = PartId::ALL.len();
    let want = format!("ERR ed part takes 1-{max}\n");
    for line in [
        "ed part 0\n",
        "ed part 7\n",
        "ed part x\n",
        "ed part\n",
        "ed part -1\n",
    ] {
        assert_eq!(ask(&mut f, line), want, "{line}");
    }
    assert!(ask(&mut f, "ed part 2 3\n").starts_with("ERR ed takes "));
    apply(&mut f);
    assert_eq!(f.ui.active_part, P1);
}

#[test]
fn part_without_a_queue_is_not_in_this_build() {
    let mut f = Fake::new();
    f.ed = None;
    assert_eq!(
        ask(&mut f, "ed part 2\n"),
        "ERR ed part is not in this build\n"
    );
}

/// `ed part` straight into the UI pass, as the shell applies it.
fn ed_part(f: &mut Fake, n: u32) {
    assert_eq!(ask(f, &format!("ed part {n}\n")), "OK\n");
    apply(f);
}

/// MIX + SEQ: learn armed on the page's focused cell.
#[cfg(feature = "midi-map")]
fn arm_learn(f: &mut Fake) {
    use chimera_core::ui::learn::Learn;
    feed(
        &mut f.ui,
        Input::chord(ButtonId::Mix, ButtonId::Seq).at(10_000),
    );
    feed(
        &mut f.ui,
        Input::release(ButtonId::Seq)
            .and_held(ButtonId::Mix)
            .at(10_100),
    );
    feed(&mut f.ui, Input::release(ButtonId::Mix).at(10_133));
    assert!(matches!(f.ui.learn(), Learn::Armed { .. }));
}

#[test]
fn part_drops_a_prompt_as_its_key_does() {
    use chimera_core::project::{PartFrom, PartSource};
    let open = |f: &mut Fake| {
        f.ui.edit_to(P1, cutoff(), 500.0);
        let src = PartSource {
            part: P1,
            from: PartFrom::Init(EngineType::Va),
        };
        assert!(f.ui.ask_replace_for_test(src), "an edited Part asks");
    };
    let mut keyed = Fake::new();
    open(&mut keyed);
    feed(&mut keyed.ui, Input::press(ButtonId::B2));
    let mut f = Fake::new();
    open(&mut f);
    ed_part(&mut f, 2);
    assert_eq!(f.ui.prompt_kind_for_test(), None);
    assert_eq!(keyed.ui.prompt_kind_for_test(), None);
    assert_eq!(f.ui.active_part, P2);
    assert_eq!(f.ui.location(), keyed.ui.location());
}

// Learn is MIDI MAP's.
#[cfg(feature = "midi-map")]
#[test]
fn part_waits_for_a_job_and_keeps_learn_as_its_key_does() {
    use chimera_core::ui::learn::Learn;
    let mut f = Fake::new();
    arm_learn(&mut f);
    f.ui.queue_load_list_for_test();
    assert!(f.ui.job_queued_for_test());
    let at = f.ui.location();
    ed_part(&mut f, 2);
    assert_eq!(f.ui.active_part, P1);
    assert_eq!(f.ui.location(), at);
    assert!(
        matches!(f.ui.learn(), Learn::Armed { .. }),
        "the key breaks before learn"
    );
}

#[test]
fn part_from_the_mixer_goes_where_its_key_does() {
    let mut keyed = Fake::new();
    feed(&mut keyed.ui, Input::press(ButtonId::B1));
    let mixer = keyed.ui.location();
    assert!(mixer.part().is_some_and(|p| p == P1));
    feed(&mut keyed.ui, Input::press(ButtonId::B2));
    let mut f = Fake::new();
    feed(&mut f.ui, Input::press(ButtonId::B1));
    assert_eq!(f.ui.location(), mixer);
    ed_part(&mut f, 2);
    assert_eq!(f.ui.active_part, P2);
    assert_eq!(f.ui.location(), keyed.ui.location());
}

#[test]
fn part_wakes_the_screen_only_when_it_moves() {
    let mut f = Fake::new();
    f.ui.step_idle(24 * 3_600_000, false);
    assert!(f.ui.asleep());
    ed_part(&mut f, 1);
    assert!(f.ui.asleep(), "nothing moved");
    ed_part(&mut f, 2);
    assert!(!f.ui.asleep());
}

#[test]
fn part_numbers_count_from_one() {
    assert_eq!(PartId::from_number(0), None);
    assert_eq!(PartId::from_number(1), Some(P1));
    assert_eq!(PartId::from_number(2), Some(P2));
    let last = PartId::ALL.len() as u32;
    assert_eq!(PartId::from_number(last), PartId::ALL.last().copied());
    assert_eq!(PartId::from_number(last + 1), None);
    assert_eq!(PartId::from_number(u32::MAX), None);
    for p in PartId::ALL {
        assert_eq!(PartId::from_number(u32::from(p.number())), Some(p));
    }
}

/// Where a test starts, by name.
type Start = (&'static str, fn(&mut Fake));

#[test]
fn part_from_off_its_ladder_comes_back_as_its_key_does() {
    use chimera_core::ui::settings::{Screen, screen_path};
    let starts: [Start; _] = [
        ("SETTINGS", |f| screen::tap(&mut f.ui, ButtonId::Menu)),
        ("LOAD PROJECT", |f| {
            f.ui.go_for_test(Location::settings_at(screen_path(Screen::LoadProject), 0))
        }),
        ("browser", |f| {
            feed(&mut f.ui, Input::chord(ButtonId::Edit, ButtonId::B1))
        }),
        #[cfg(feature = "midi-map")]
        ("MIDI MAP", |f| {
            f.ui.go_for_test(Location::settings_at(screen_path(Screen::MidiMap), 0))
        }),
    ];
    for (name, start) in starts {
        let mut keyed = Fake::new();
        start(&mut keyed);
        let off = keyed.ui.location();
        assert_eq!(keyed.ui.active_part, P1, "{name}");
        feed(&mut keyed.ui, Input::press(ButtonId::B1));
        assert_ne!(keyed.ui.location(), off, "{name}: the key comes back");
        let mut f = Fake::new();
        start(&mut f);
        assert_eq!(f.ui.location(), off, "{name}");
        ed_part(&mut f, 1);
        assert_eq!(f.ui.location(), keyed.ui.location(), "{name}");
    }
}

#[test]
fn part_on_its_own_mixer_stays_put() {
    let mut f = Fake::new();
    feed(&mut f.ui, Input::press(ButtonId::B1));
    let at = f.ui.location();
    assert!(at.part() == Some(P1));
    ed_part(&mut f, 1);
    assert_eq!(f.ui.location(), at);
}

#[test]
fn a_key_and_ed_part_in_one_frame_land_once() {
    let mut keyed = Fake::new();
    feed(&mut keyed.ui, Input::press(ButtonId::B2));
    let mut f = Fake::new();
    assert_eq!(ask(&mut f, "ed part 2\n"), "OK\n");
    // One frame as the shells run it: the hand's input, then the console's.
    feed(&mut f.ui, Input::press(ButtonId::B2));
    apply(&mut f);
    assert_eq!(f.ui.location(), keyed.ui.location());
}

/// The unit's refusal of a Part it hasn't, for the editor's tests to pin
/// its Part count against (its `UnitTest`, in chimera-releases, through
/// the editor kit).
#[test]
fn writes_editor_part_fixture() {
    let mut f = Fake::new();
    let text = ask(&mut f, "ed part 0\n");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/editor/part-refusal.txt");
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(on_disk == text, "BLESS=1 rewrites {}", path.display());
}

/// The proof trait's name, never spelled whole in this file's code: the
/// scan below reads this file too.
fn proof_word() -> String {
    ["Editor", "Proof"].concat()
}

/// How often `text` names the proof trait outside its comment lines. Any
/// naming counts, not an `impl` line alone: an alias (`use … as`) names
/// it once, and an impl split across lines names it on one of them.
fn proof_mentions(text: &str) -> usize {
    let word = proof_word();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .map(|l| l.matches(word.as_str()).count())
        .sum()
}

/// The review's I3: the scene's yes takes the engine's `Held`, made only
/// by `Held::check` (its fields private to the engine, a doctest there);
/// a load's `discard` takes the proof trait, and the workspace names that
/// trait in two files only: where the engine declares and takes it, and
/// `ed`'s one implementor (`project::Discard`, made by the `discard`
/// word, its field private to its module). The backstop behind the
/// types: a new implementor, however it is spelled, is a new mention.
#[test]
fn only_the_ed_path_proves_an_editors_yes() {
    use std::path::Path;
    fn walk(dir: &Path, out: &mut Vec<(String, usize, String)>, root: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out, root);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                let n = proof_mentions(&text);
                if n > 0 {
                    let at = p.strip_prefix(root).unwrap().to_str().unwrap();
                    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    out.push((at.to_string(), n, flat));
                }
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = Vec::new();
    for c in std::fs::read_dir(root).unwrap().flatten() {
        let name = c.file_name();
        if name.to_str().is_some_and(|n| n.starts_with("chimera-")) {
            walk(&c.path().join("src"), &mut found, root);
            walk(&c.path().join("tests"), &mut found, root);
        }
    }
    found.sort();
    let got: Vec<(&str, usize)> = found.iter().map(|(a, n, _)| (a.as_str(), *n)).collect();
    // The engine: the trait's declaration and `editor_discard`'s argument.
    let want = [
        ("chimera-core/src/console/ed/project.rs", 1),
        ("chimera-engine/src/confirm.rs", 2),
    ];
    assert_eq!(got, want);
    let word = proof_word();
    let the_impl = format!(
        "impl chimera_engine::confirm::{word}<crate::project::ProjectSource> for Discard {{}}"
    );
    assert!(found[0].2.contains(&the_impl), "{the_impl}");
    let the_trait = format!("pub trait {word}<T: Witnessed> {{}}");
    assert!(found[1].2.contains(&the_trait), "{the_trait}");
}

/// The scan's two old blind spots: an implementor under an alias, and an
/// `impl` split across lines. Comment lines alone are no mention.
#[test]
fn the_proof_scan_sees_an_alias_and_a_split_impl() {
    let word = proof_word();
    let alias = format!(
        "use chimera_engine::confirm::{word} as P;\nimpl P<ProjectSource> for Forged {{}}\n"
    );
    assert_eq!(proof_mentions(&alias), 1);
    let split = format!(
        "impl\n    chimera_engine::confirm::{word}<ProjectSource>\n    for Forged\n{{\n}}\n"
    );
    assert_eq!(proof_mentions(&split), 1);
    let comments = format!("/// `{word}`\n// {word}\n//! {word}\nstruct Plain;\n");
    assert_eq!(proof_mentions(&comments), 0);
}
