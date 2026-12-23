// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// refusals over the protocol: `refused <ADDR> "<reason>"` in since

/// `since`'s `refused` lines, each a line of its own (no other line says
/// the word), and the last answer's number (`answers`).
fn refused_lines(f: &mut Fake, n: u32) -> (Vec<String>, u32) {
    let (all, m, _) = answers(f, n);
    let lines: Vec<String> = all
        .into_iter()
        .flatten()
        .inspect(|l| assert!(l.starts_with("refused ") || !l.contains("refused "), "{l}"))
        .filter(|l| l.starts_with("refused "))
        .collect();
    (lines, m)
}

/// A turn the box refuses is said in the next `since`, in the toast's
/// own words, once.
#[test]
fn a_refused_turn_is_said_in_since_in_the_toasts_words() {
    // TAPE: a streamed source.
    let mut f = streamed_at_deck();
    let (_, m) = refused_lines(&mut f, 0);
    f.ui.step_toast(60_000);
    set(&mut f, "TAPE_ENG.MODEL", "#2");
    let said = toast(&mut f).unwrap();
    let (lines, m) = refused_lines(&mut f, m);
    assert_eq!(lines, [format!("refused TAPE_ENG.MODEL \"{said}\"")]);
    assert_eq!(said, "SCRUB NEEDS RAM · STREAMED");
    // Reported: gone from the next answer.
    assert!(refused_lines(&mut f, m).0.is_empty());

    // ALGO: the formant budget.
    let mut f = fake(EngineType::Algo);
    let (_, mut m) = refused_lines(&mut f, 0);
    let formant = OpKind::Formant.code();
    let mut said = vec![];
    for op in Op::ALL {
        let a = ParamAddr::new(
            BlockRef::AlgoOp(op),
            chimera_engine::dsp::algo::params::AlgoOpParams::WAVE,
        );
        set(&mut f, &ed(a), &format!("#{formant}"));
        let (lines, n) = refused_lines(&mut f, m);
        m = n;
        said.extend(lines);
    }
    assert!(!said.is_empty(), "the budget never refused");
    for l in &said {
        assert!(
            l.starts_with("refused OP_") && l.ends_with(".WAVE \"FORMANT BUDGET FULL\""),
            "{l}"
        );
    }

    // DRUM: a 9th group, kit_groups' words, on the pad it was sent for.
    let mut f = fake(EngineType::Drum);
    let (_, m) = refused_lines(&mut f, 0);
    f.ui.step_toast(60_000);
    set(&mut f, "PAD3.CHOKE", "OFF");
    let said = toast(&mut f).unwrap();
    assert!(said.contains("GROUPS"), "{said}");
    let (lines, _) = refused_lines(&mut f, m);
    assert_eq!(lines, [format!("refused PAD3.CHOKE \"{said}\"")]);
}

/// One line an address, its newest words, in the order first refused: a
/// refusal again there takes no slot (ADR 0337).
#[test]
fn since_says_an_address_refused_again_once() {
    let mut f = streamed_at_deck();
    let (_, m) = refused_lines(&mut f, 0);
    // SCRUB, PING, SCRUB, PING, SCRUB: two addresses.
    for i in 0..5 {
        if i % 2 == 0 {
            set(&mut f, "TAPE_ENG.MODEL", "#2");
        } else {
            set(&mut f, &ed(held::DIRECTION), "#3");
        }
    }
    let (lines, m) = refused_lines(&mut f, m);
    let scrub = "refused TAPE_ENG.MODEL \"SCRUB NEEDS RAM · STREAMED\"";
    let ping = format!(
        "refused {} \"PING NEEDS RAM · STREAMED\"",
        ed(held::DIRECTION)
    );
    assert_eq!(lines, [scrub, ping.as_str()]);
    assert!(refused_lines(&mut f, m).0.is_empty());
}

/// A set refused at `ERR` time says so in its own answer: since never
/// repeats it. Nor is a landed set, or a refused one to the value it has.
#[test]
fn since_says_only_the_turns_refusals() {
    let mut f = streamed_at_deck();
    let (_, m) = refused_lines(&mut f, 0);
    assert_eq!(
        ask(&mut f, "ed set TAPE_ENG.MODEL #99\n"),
        "ERR ed set TAPE_ENG.MODEL has no such option\n"
    );
    apply(&mut f);
    let (lines, m) = refused_lines(&mut f, m);
    assert!(lines.is_empty(), "{lines:?}");
    // A landed set.
    set(&mut f, "TAPE_ENG.MODEL", "#0");
    let (lines, _) = refused_lines(&mut f, m);
    assert!(lines.is_empty(), "{lines:?}");
}

/// A line that is no `since` answer keeps the refusals for the next.
#[test]
fn a_refusal_waits_for_a_since_answer() {
    let mut f = streamed_at_deck();
    let (_, m) = refused_lines(&mut f, 0);
    set(&mut f, "TAPE_ENG.MODEL", "#2");
    // An `ERR` answer (a malformed since) reports nothing and keeps them.
    assert!(ask(&mut f, "ed since x\n").starts_with("ERR "));
    let (lines, _) = refused_lines(&mut f, m);
    assert_eq!(lines.len(), 1, "{lines:?}");
}

/// A refusal is its Part's: a whole answer (another Part, or `since 0`)
/// says none, and Part 2's answers never carry Part 1's.
#[test]
fn a_refusal_stays_with_its_part() {
    let p2 = PartId::ALL[1];
    let mut f = fake(EngineType::Drum);
    screen::init_part_engine(&mut f.ui, p2, EngineType::Drum);
    // Part 1's PAD3 CHOKE refused, then Part 2 followed: its whole answer
    // has no refusal, nor has the diff after it.
    let (_, m) = refused_lines(&mut f, 0);
    set(&mut f, "PAD3.CHOKE", "OFF");
    assert_eq!(ask(&mut f, "ed part 2\n"), "OK\n");
    apply(&mut f);
    let (lines, m) = refused_lines(&mut f, m);
    assert!(lines.is_empty(), "Part 2's whole answer: {lines:?}");
    let (lines, m) = refused_lines(&mut f, m);
    assert!(lines.is_empty(), "Part 2's diff: {lines:?}");
    // Queued for Part 1, applied after Part 2 is followed: Part 1's still.
    assert_eq!(ask(&mut f, "ed part 1\n"), "OK\n");
    apply(&mut f);
    let (_, m) = refused_lines(&mut f, m);
    assert_eq!(ask(&mut f, "ed set PAD3.CHOKE OFF\n"), "OK queued\n");
    assert_eq!(ask(&mut f, "ed part 2\n"), "OK\n");
    apply(&mut f);
    let (lines, m) = refused_lines(&mut f, m);
    assert!(lines.is_empty(), "Part 2 after Part 1's set: {lines:?}");
    let (lines, _) = refused_lines(&mut f, m);
    assert!(lines.is_empty(), "{lines:?}");
    // `since 0` is a stranger's number: it drops no refusal (ADR 0337).
    // Its whole PART says none; the first diff after says it, once.
    let mut f = fake(EngineType::Drum);
    let (_, _) = refused_lines(&mut f, 0);
    set(&mut f, "PAD3.CHOKE", "OFF");
    let (mut lines, m) = refused_lines(&mut f, 0);
    let (more, m) = refused_lines(&mut f, m);
    lines.extend(more);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(refused_lines(&mut f, m).0.is_empty());
}

/// A choice held on the box keeps the focus a set elsewhere on its page
/// would take (ADR 0331): DIRECTION's hold stays shown, its cell focused,
/// under MODEL's refused set (a refused set takes the focus otherwise).
#[test]
fn a_set_beside_a_held_choice_leaves_the_focus() {
    use chimera_core::dsp::tape_engine::TapeEngineParams;
    use chimera_hal::EncoderId;
    let mut f = streamed_at_deck();
    screen::feed(&mut f.ui, screen::Input::turn(EncoderId::D, 1));
    assert!(f.ui.held_choice().is_some(), "DIRECTION held");
    let held = f.ui.focused_slot();
    let model = ParamAddr::new(BlockRef::TapeEngine, TapeEngineParams::MODEL);
    let def = f.ui.page_def();
    let ctx = f.ui.slot_ctx_for_test();
    let at = (0..6).find(|&i| slot_addr(def, i, &ctx) == Some(model));
    assert!(
        at.is_some_and(|i| i != held),
        "MODEL is another cell of the page shown"
    );
    set(&mut f, "TAPE_ENG.MODEL", "#2");
    assert_eq!(f.ui.focused_slot(), held);
    assert!(f.ui.held_choice().is_some());
}

#[test]
fn a_landed_ed_set_is_silent_and_another_cell_leaves_the_hold() {
    use chimera_core::dsp::tape_engine::TapeEngineParams;
    use chimera_hal::EncoderId;
    let mut f = streamed_at_deck();
    screen::feed(&mut f.ui, screen::Input::turn(EncoderId::D, 1));
    assert!(f.ui.held_choice().is_some(), "DIRECTION held");
    // AGE lands, says nothing, and DIRECTION's hold stays.
    let age = ed(ParamAddr::new(BlockRef::TapeEngine, TapeEngineParams::AGE));
    let (now, _) = get(&mut f, &age);
    f.ui.step_toast(60_000);
    set(&mut f, &age, &format!("{now}"));
    assert_eq!(toast(&mut f), None, "a landed set is silent");
    assert!(f.ui.held_choice().is_some(), "another cell leaves the hold");
    // So does a refused set on another cell: MODEL's SCRUB.
    set(&mut f, "TAPE_ENG.MODEL", "#2");
    assert!(
        f.ui.held_choice().is_some(),
        "a refusal elsewhere leaves it"
    );
    // ALGO: a WAVE that lands says nothing either.
    let mut f = fake(EngineType::Algo);
    let wave = ed(ParamAddr::new(
        BlockRef::AlgoOp(Op::ALL[0]),
        chimera_engine::dsp::algo::params::AlgoOpParams::WAVE,
    ));
    f.ui.step_toast(60_000);
    set(&mut f, &wave, "#1");
    assert_eq!(toast(&mut f), None);
}

#[test]
fn a_refused_set_to_the_value_it_has_changes_nothing() {
    use chimera_core::block::Block;
    use chimera_core::dsp::tape_engine::TapeEngineParams;
    use chimera_hal::EncoderId;
    // DIRECTION already PING-PONG on a streamed source: refused, but no
    // change. The box's held REVERSE stays and nothing is said.
    let mut f = streamed_at_deck();
    f.ui.project_mut()
        .edit_part(P1)
        .sound
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .set(TapeEngineParams::MODE, 3.0);
    screen::feed(&mut f.ui, screen::Input::turn(EncoderId::D, -2));
    let held = f.ui.held_choice().map(|s| s.held);
    assert!(held.is_some(), "REVERSE held");
    f.ui.step_toast(60_000);
    set(&mut f, &ed(held::DIRECTION), "#3");
    assert_eq!(f.ui.held_choice().map(|s| s.held), held, "the hold stays");
    assert_eq!(toast(&mut f), None, "nothing to say");
}

/// INIT DRUM, pad 3's CHOKE held at OFF on the box (a 9th group), as
/// drum_groups_door_test's.
fn choke_held() -> Fake {
    use chimera_hal::{ButtonId, EncoderId};
    let mut f = Fake::new();
    screen::stack_map(&mut f.ui);
    screen::load_init(&mut f.ui, EngineType::Drum);
    screen::feed(&mut f.ui, screen::Input::turn(EncoderId::A, 1));
    screen::feed(&mut f.ui, screen::Input::turn(EncoderId::A, 1));
    assert_eq!(f.ui.selected_pad(P1), pad(3));
    screen::tap(&mut f.ui, ButtonId::Edit);
    for d in [1, -1, -1] {
        screen::feed(&mut f.ui, screen::Input::turn(EncoderId::B, d));
    }
    assert!(f.ui.held_choice().is_some(), "OFF held on pad 3");
    f
}

#[test]
fn an_ed_set_on_another_pads_choke_leaves_the_hold() {
    let mut f = choke_held();
    // Pad 1's CHOKE to the OFF it has: pad 3's hold stays.
    set(&mut f, "PAD1.CHOKE", "OFF");
    assert!(f.ui.held_choice().is_some(), "a no-op on pad 1");
    // Pad 6 (B with pad 7) to OFF: refused, still pad 3's.
    set(&mut f, "PAD6.CHOKE", "OFF");
    assert!(f.ui.held_choice().is_some(), "a refusal on pad 6");
    assert_eq!(f.ui.selected_pad(P1), pad(3));
    // Pad 3's own refused set ends it.
    set(&mut f, "PAD3.CHOKE", "OFF");
    assert!(f.ui.held_choice().is_none(), "pad 3's set ends it");
}

/// The editor's engine list is the firmware's: every engine the box plays,
/// in its order (`EngineType::PLAYABLE`, which holds all of `ALL`), for the
/// Elm test that `Unit.allEngines` names each and no other.
#[test]
fn writes_editor_engines_fixture() {
    // PRISM plays once its engine sounds (PRISM Task 6).
    for e in EngineType::ALL.into_iter().filter(|&e| e != EngineType::Prism) {
        assert!(EngineType::PLAYABLE.contains(&e), "{e:?} plays");
    }
    let text: String = EngineType::PLAYABLE
        .iter()
        .map(|e| format!("{}\n", e.disk_ident_for_test()))
        .collect();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/editor/engines.txt");
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        on_disk == text,
        "the engines changed: BLESS=1 rewrites {}",
        path.display()
    );
}

/// ADR 0318: NONE is a MACHINE option, its number 12 past slice 1's
/// (NIMBLE's follow it, ADR 0381), and a panel of its own (no knobs); the
/// editor sets it by its number and reads it back.
#[test]
fn none_is_a_machine_option_and_panel() {
    let mut f = fake(EngineType::Drum);
    let text = page_texts(&mut f, EngineType::Drum).join("");
    let none = Machine::SLICE_1;
    assert!(
        text.contains(&format!("opt PAD1.MACHINE {none} \"NONE\"\n")),
        "NONE at 12"
    );
    assert!(text.contains("panel PAD1_MCH NONE\n"));
    let (_, m, _) = since(&mut f, 0);
    set(&mut f, "PAD4.MACHINE", &format!("#{none}"));
    assert_eq!(
        get(&mut f, "PAD4.MACHINE"),
        (none as f32, "NONE".to_string())
    );
    let (lines, _, _) = since(&mut f, m);
    assert!(
        lines.contains(&"panel PAD4_MCH NONE".to_string()),
        "{lines:?}"
    );
}

/// Each engine's INIT panels, `ed since 0`'s `panel` lines on Part 1 that
/// its own schema describes (the buses' are MIXER's), for the editor's
/// layout tests (the editor kit's `<engine>-init.txt`).
#[test]
fn writes_editor_init_fixtures() {
    for e in [EngineType::Algo].into_iter().chain(OTHERS) {
        let mut f = fake(e);
        let described: BTreeSet<String> = page_texts(&mut f, e)
            .iter()
            .flat_map(|t| t.lines())
            .filter_map(|l| l.strip_prefix("panel "))
            .filter_map(|l| l.split(' ').next())
            .map(str::to_string)
            .collect();
        let text: String = ask(&mut f, "ed since 0\n")
            .lines()
            .filter(|l| {
                l.strip_prefix("panel ")
                    .and_then(|l| l.split(' ').next())
                    .is_some_and(|n| described.contains(n))
            })
            .map(|l| format!("{l}\n"))
            .collect();
        let name = e.disk_ident_for_test().to_lowercase();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/editor/{name}-init.txt"));
        if std::env::var_os("BLESS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            on_disk == text,
            "the INIT panels changed: BLESS=1 rewrites {}",
            path.display()
        );
    }
}
