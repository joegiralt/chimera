// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The prompt panel and NAMING (settings spec § Screens): any encoder picks, EDIT
//! confirms and MENU and SEQ cancel; B*n* drops either and acts.

mod screen;

use chimera_core::name::ProjectName;
use chimera_core::orbit::scene::SceneIdx;
use chimera_core::params::EngineType;
use chimera_core::project::{Line, PartFrom, PartId, PartSet, PartSource, SlotId, Subject};
use chimera_core::storage::ProjectId;
use chimera_core::ui::busy::ToastStep;
use chimera_core::ui::hold::{HoldGates, Presses, SeqHold, SeqKey, SeqTurn};
use chimera_core::ui::nav::{ListAt, Location};
use chimera_core::ui::page::PageLayout;
use chimera_core::ui::perf::PerfStats;
use chimera_core::ui::region::{MAX_REGIONS, PROMPT, RegionKind, layout_regions, settings_regions};
use chimera_core::ui::settings::naming::{Naming, NamingOut, proposed_name};
use chimera_core::ui::settings::prompt::{
    AlsoUses, AlsoUsesAnswer, Answer, CardChanged, Choice, Clear, ClearScene, ClearSlot, Delete,
    EnterDfu, Load, NameExists, Prompt, Reload, ReloadScene, Replace, ReplaceAnswer as R,
    ReplaceTo, SaveOver, SaveSceneOver, fits, with_view,
};
use chimera_core::ui::settings::view::{Crumb, Crumbs};
use chimera_core::ui::{UiState, theme};
use chimera_hal::{ButtonId, Controls, EncoderId};
use screen::*;

const NO_PRESS: Presses = Presses::NONE;

/// The gates' presses over `frames`: the last frame's.
fn pressed(frames: &[Input]) -> Presses {
    let mut gates = HoldGates::new();
    frames.iter().fold(NO_PRESS, |_, keys| {
        let seq = SeqKey::of(keys.edges(ButtonId::Seq), keys.edges(ButtonId::Mix));
        gates.step(keys, SeqHold::of(seq, SeqTurn::Untouched))
    })
}

/// EDIT's press.
fn edit_press() -> Presses {
    pressed(&[Input::press(ButtonId::Edit).at(0)])
}

fn turn(e: EncoderId, d: i8) -> Input {
    Input::turn(e, d)
}

#[test]
fn prompt_picks_with_a_and_clamps() {
    let mut c = Choice::<R>::new();
    assert_eq!(c.picked(), R::SavePartFirst);
    assert_eq!(c.input(5, &NO_PRESS), None);
    assert_eq!(c.picked(), R::Cancel);
    c.input(-9, &NO_PRESS);
    assert_eq!(c.picked(), R::SavePartFirst);
    let mut two = Choice::<AlsoUsesAnswer>::new();
    two.input(5, &NO_PRESS);
    assert_eq!(two.picked(), AlsoUsesAnswer::Leave);
}

#[test]
fn edit_confirms_and_menu_and_seq_cancel_on_release() {
    let mut gates = HoldGates::new();
    let mut c = Choice::<R>::new();
    c.input(1, &NO_PRESS);
    let mut frame = |c: &mut Choice<R>, i: Input| {
        let p = gates.step(
            &i,
            SeqHold::of(
                SeqKey::of(i.edges(ButtonId::Seq), i.edges(ButtonId::Mix)),
                SeqTurn::Untouched,
            ),
        );
        c.input(i.encoder_delta(EncoderId::A) as i32, &p)
    };
    assert_eq!(
        frame(&mut c, Input::press(ButtonId::Edit).at(0)).map(Answer::picked),
        Some(Some(R::Replace))
    );
    for (b, t) in [(ButtonId::Menu, 200), (ButtonId::Seq, 400)] {
        assert_eq!(frame(&mut c, Input::press(b).at(t)), None);
        assert_eq!(
            frame(&mut c, Input::release(b).at(t + 100)).map(Answer::picked),
            Some(None)
        );
    }
}

#[test]
fn edit_with_a_turn_confirms_the_pick_shown() {
    let mut c = Choice::<R>::new();
    let edit = edit_press();
    assert_eq!(
        c.input(1, &edit).map(Answer::picked),
        Some(Some(R::SavePartFirst))
    );
}

/// A destructive pill is never the one a prompt opens on.
#[test]
fn prompts_open_on_the_safe_pill() {
    use chimera_core::ui::settings::prompt::{
        ClearAnswer, ClearSceneAnswer, DeleteAnswer, DfuAnswer, PurgeAnswer, ReloadSceneAnswer,
        SaveOverAnswer, SaveSceneOverAnswer,
    };
    macro_rules! safe {
        ($($a:ident),+) => {$(
            assert_eq!(Choice::<$a>::new().picked(), $a::Cancel, stringify!($a));
        )+};
    }
    safe!(
        DeleteAnswer,
        ClearAnswer,
        SaveOverAnswer,
        SaveSceneOverAnswer,
        ClearSceneAnswer,
        ReloadSceneAnswer,
        DfuAnswer,
        PurgeAnswer
    );
    assert_eq!(Choice::<R>::new().picked(), R::SavePartFirst);
    assert_eq!(
        Choice::<chimera_core::ui::settings::prompt::LoadAnswer>::new().picked(),
        chimera_core::ui::settings::prompt::LoadAnswer::SaveThenLoad
    );
    assert_eq!(
        Choice::<chimera_core::ui::settings::prompt::NameExistsAnswer>::new().picked(),
        chimera_core::ui::settings::prompt::NameExistsAnswer::KeepBoth
    );
}

/// Part 1 edited, then a replace from slot 5 asks.
fn asking() -> (UiState, chimera_core::preset::Sound) {
    asking_on(|_| {})
}

fn asking_on(go: impl FnOnce(&mut UiState)) -> (UiState, chimera_core::preset::Sound) {
    let mut ui = UiState::new();
    init_part(&mut ui, PartId::ALL[0]);
    go(&mut ui);
    ui.params_mut().filter.cutoff *= 0.5;
    let before = chimera_core::preset::Sound::clone(&ui.project().part(PartId::ALL[0]).sound);
    let src = PartSource {
        part: PartId::ALL[0],
        from: PartFrom::Slot(SlotId::ALL[4]),
    };
    assert!(ui.ask_replace_for_test(src));
    assert!(ui.prompt_open());
    (ui, before)
}

fn kept(ui: &UiState, before: &chimera_core::preset::Sound) -> bool {
    ui.project().part(PartId::ALL[0]).sound.bits_eq(before)
}

#[test]
fn bn_drops_an_open_prompt() {
    let (mut ui, before) = asking();
    feed(&mut ui, Input::press(ButtonId::B3));
    assert_eq!(
        ui.location(),
        Location::part_home(PartId::ALL[2], EngineType::Algo)
    );
    assert!(!ui.prompt_open());
    assert!(kept(&ui, &before));
    // Nothing is left for a later EDIT to confirm.
    tap(&mut ui, ButtonId::Edit);
    assert!(kept(&ui, &before));
}

#[test]
fn mix_bn_drops_it_too_and_edit_bn_does_not() {
    let (mut ui, _) = asking();
    feed(&mut ui, Input::chord(ButtonId::Edit, ButtonId::B2));
    assert!(ui.prompt_open());
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::B2));
    assert!(!ui.prompt_open());
    assert_eq!(ui.location().part(), Some(PartId::ALL[1]));
}

#[test]
fn a_prompt_takes_every_other_key() {
    let (mut ui, before) = asking();
    let at = ui.location();
    for b in [ButtonId::Plus, ButtonId::Minus] {
        tap(&mut ui, b);
    }
    hold(&mut ui, ButtonId::Menu);
    feed(&mut ui, turn(EncoderId::C, 9));
    assert_eq!(ui.location(), at);
    assert!(ui.prompt_open());
    assert!(kept(&ui, &before));
}

/// A to `steps` down the pills, then EDIT.
fn answer(ui: &mut UiState, steps: i8) {
    feed(ui, turn(EncoderId::A, -9));
    feed(ui, turn(EncoderId::A, steps));
    tap(ui, ButtonId::Edit);
    assert!(!ui.prompt_open());
}

#[test]
fn each_answer_does_what_it_says() {
    let (mut ui, before) = asking();
    tap(&mut ui, ButtonId::Menu);
    assert!(!ui.prompt_open());
    assert!(kept(&ui, &before), "MENU keeps the Part");

    let (mut ui, before) = asking();
    feed(&mut ui, turn(EncoderId::A, 1));
    assert_eq!(ui.prompt_pick(), Some(1), "any encoder moves the highlight");
    tap(&mut ui, ButtonId::Seq);
    assert!(!ui.prompt_open());
    assert!(kept(&ui, &before), "SEQ keeps the Part");

    let (mut ui, before) = asking();
    answer(&mut ui, 2);
    assert!(kept(&ui, &before), "the CANCEL pill keeps the Part");

    let (mut ui, before) = asking();
    let free = ui.project().pool().first_free().unwrap();
    answer(&mut ui, 0);
    assert!(
        ui.project()
            .pool()
            .get(free)
            .unwrap()
            .to_sound()
            .bits_eq(&before),
        "SAVE PART FIRST saves the edit"
    );
    assert!(!kept(&ui, &before), "then replaces");

    let (mut ui, before) = asking();
    answer(&mut ui, 1);
    assert!(!kept(&ui, &before), "REPLACE replaces");
}

#[test]
fn the_screen_beneath_freezes_and_closing_redraws_it() {
    // OSC's viz draws the live output.
    let (mut ui, _) = asking_on(to_osc);
    let mut fb = Fb::new();
    let perf = PerfStats::zero();
    let mut scope = scope_fixture();
    ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    let inside = (24, 150);
    let panel = fb.at(inside.0, inside.1);
    assert_eq!(panel, theme::PANEL);
    // The viz beneath would move: nothing redraws.
    scope.iter_mut().for_each(|s| *s = -*s * 0.5);
    let flushed = ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    assert!(flushed.iter().all(|&f| f == (0, 0)), "{flushed:?}");
    // A new pick redraws the panel alone.
    feed(&mut ui, turn(EncoderId::A, 1));
    let flushed = ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    assert_eq!(flushed[0], (PROMPT.1, PROMPT.2));
    assert!(flushed[1..].iter().all(|&f| f == (0, 0)), "{flushed:?}");

    tap(&mut ui, ButtonId::Menu);
    let flushed = ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    let rows: u16 = flushed.iter().map(|&(a, b)| b - a).sum();
    assert_eq!(rows, theme::SCREEN_H as u16, "the whole screen redraws");
    assert_ne!(fb.at(inside.0, inside.1), panel);
}

#[test]
fn a_prompt_over_a_page_blanks_between_the_header_and_the_map() {
    let (mut ui, _) = asking();
    settle(&mut ui);
    let (perf, audio, scope) = (PerfStats::zero(), audio_fixture(), scope_fixture());
    let mut fb = Fb::new();
    ui.render_dirty_with_audio(&mut fb, &perf, Some(&audio), &scope);
    let panel =
        |x: i32, y: i32| (14..226).contains(&x) && (PROMPT.1 as i32..PROMPT.2 as i32).contains(&y);
    for y in theme::HEADER_BOTTOM..theme::MAP_TOP {
        for x in 0..theme::SCREEN_W {
            if !panel(x, y) {
                assert_eq!(fb.at(x, y), theme::BG, "({x}, {y})");
            }
        }
    }
    assert_eq!(fb.at(24, 150), theme::PANEL);

    tap(&mut ui, ButtonId::Menu);
    settle(&mut ui);
    ui.render_dirty_with_audio(&mut fb, &perf, Some(&audio), &scope);
    assert!(
        fb.px == render_ui(&ui).px,
        "closed, the page is as a full draw"
    );
}

#[test]
fn a_prompt_over_a_list_blanks_the_list() {
    let mut ui = UiState::new();
    tap(&mut ui, ButtonId::Menu);
    let mut fb = Fb::new();
    let perf = PerfStats::zero();
    let scope = scope_fixture();
    ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    let row0 = (theme::LIST_TEXT_X..120).any(|x| (34..58).any(|y| fb.at(x, y) != theme::BG));
    assert!(row0, "the list draws");
    ui.params_mut().filter.cutoff *= 0.5;
    let src = PartSource {
        part: PartId::ALL[0],
        from: PartFrom::Slot(SlotId::ALL[4]),
    };
    assert!(ui.ask_replace_for_test(src));
    ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    let row0 = (0..240).any(|x| (34..58).any(|y| fb.at(x, y) != theme::BG));
    assert!(!row0, "nothing of the list shows above the panel");
}

fn naming(s: &str) -> Naming {
    Naming::new(s)
}

fn edit(n: &mut Naming, i: Input) -> Option<NamingOut> {
    n.input(&i, &NO_PRESS)
}

fn save(n: &mut Naming) -> Option<NamingOut> {
    let p = edit_press();
    n.input(&Input::default(), &p)
}

#[test]
fn naming_edits_per_encoder() {
    let mut n = naming("DUB-042");
    edit(&mut n, turn(EncoderId::A, -10));
    assert_eq!(n.cursor(), 0);
    edit(&mut n, turn(EncoderId::B, 1));
    assert_eq!(n.text(), "EUB-042");
    edit(&mut n, turn(EncoderId::D, 1));
    assert_eq!(n.text(), "eUB-042");
    edit(&mut n, turn(EncoderId::E, 1));
    assert_eq!(n.text(), "UB-042");
    edit(&mut n, turn(EncoderId::A, 10));
    edit(&mut n, turn(EncoderId::C, 1));
    assert_eq!(n.text(), "UB-0420");
    // E left deletes before the cursor.
    edit(&mut n, turn(EncoderId::A, -1));
    edit(&mut n, turn(EncoderId::E, -1));
    assert_eq!(n.text(), "UB-020");
    // C runs 0-9, space, '-'; B keeps a letter's case.
    edit(&mut n, turn(EncoderId::C, -3));
    assert_eq!(n.text(), "UB-0-0");
    edit(&mut n, turn(EncoderId::A, -10));
    edit(&mut n, turn(EncoderId::D, 1));
    edit(&mut n, turn(EncoderId::B, -1));
    assert_eq!(n.text(), "tB-0-0");
    edit(&mut n, turn(EncoderId::F, 3));
    assert_eq!(n.text(), "tB-0-0");
}

#[test]
fn naming_trims_and_refuses_empty() {
    let mut n = naming("  AB ");
    assert_eq!(
        save(&mut n),
        Some(NamingOut::Save(ProjectName::new("AB").unwrap()))
    );
    assert_eq!(save(&mut naming("   ")), Some(NamingOut::Empty));
    let mut n = naming("A");
    edit(&mut n, turn(EncoderId::E, -1));
    assert_eq!(n.text(), "");
    assert_eq!(save(&mut n), Some(NamingOut::Empty));
    let menu = pressed(&[
        Input::press(ButtonId::Menu).at(0),
        Input::release(ButtonId::Menu).at(100),
    ]);
    assert_eq!(n.input(&Input::default(), &menu), Some(NamingOut::Cancel));
}

#[test]
fn naming_caps_at_16() {
    let mut n = naming("ABCDEFGHIJKLMNOPQRST");
    assert_eq!(n.text(), "ABCDEFGHIJKLMNOP");
    edit(&mut n, turn(EncoderId::A, 20));
    assert_eq!(n.cursor(), 15);
    edit(&mut n, turn(EncoderId::C, 1));
    assert_eq!(n.text(), "ABCDEFGHIJKLMNO0");
    let mut n = naming("AB");
    for _ in 0..20 {
        edit(&mut n, turn(EncoderId::A, 1));
        edit(&mut n, turn(EncoderId::B, 1));
    }
    assert_eq!(n.text().len(), 16);
    assert_eq!(n.cursor(), 15);
    // What isn't a name's character is dropped.
    assert_eq!(naming("A_B!C").text(), "ABC");
}

#[test]
fn proposed_names() {
    let id = |n| ProjectId::new(n).unwrap();
    assert_eq!(proposed_name(id(42)).as_str(), "DRIFT-042");
    assert_eq!(proposed_name(id(1)).as_str(), "ACID-001");
    assert_eq!(proposed_name(id(1007)).as_str(), "STATIC-007");
}

fn check<P: Prompt>(p: P) {
    with_view(&p, &Choice::new(), |v| {
        assert!(fits(v), "{} / {} doesn't fit", v.question, v.reason)
    });
}

#[test]
fn every_prompt_fits() {
    let name = ProjectName::new("WWWWWWWWWWWWWWWW").unwrap();
    let (p2, p4) = (PartId::ALL[1], PartId::ALL[3]);
    let all_but = |p| {
        PartId::ALL
            .into_iter()
            .filter(|&q| q != p)
            .fold(PartSet::EMPTY, PartSet::with)
    };
    let slot = SlotId::ALL[2];
    check(Load {
        to: Some(name),
        current: name,
    });
    check(Load {
        to: None,
        current: name,
    });
    for to in [ReplaceTo::Sound, ReplaceTo::Init] {
        check(Replace { part: p2, to });
    }
    check(Reload { part: p2, slot });
    for more in [PartSet::EMPTY, all_but(p2)] {
        check(AlsoUses {
            first: p4,
            more,
            slot,
        });
    }
    check(NameExists {
        id: ProjectId::new(ProjectId::MAX).unwrap(),
        name,
    });
    for name in [
        Subject::Name(name),
        Subject::File(ProjectId::new(1).unwrap()),
    ] {
        check(Delete { name });
        check(Clear { name });
        check(SaveOver { name });
    }
    check(CardChanged);
    check(ClearSlot { slot });
    for scene in SceneIdx::ALL {
        check(SaveSceneOver { scene });
        check(ClearScene { scene });
        check(ReloadScene { scene });
    }
    check(EnterDfu);
    #[cfg(feature = "midi-map")]
    {
        use chimera_core::addr::{BlockRef, ParamAddr};
        use chimera_core::midi_map::{Binding, Feedback, Input, Mappable, Span};
        use chimera_core::params::FilterParams;
        use chimera_core::ui::settings::midi_map::MapDelete;
        let target = Mappable::new(ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF));
        check(MapDelete {
            part: PartId::ALL[0],
            entry: Some(Binding {
                input: Input::cc(119).unwrap(),
                target: target.unwrap(),
                span: Span::FULL,
                feedback: Feedback::Off,
            }),
            label: "RESONANCE",
            layer: false,
            map: None,
        });
        // The whole map's: its longest name fits.
        check(MapDelete {
            part: PartId::ALL[0],
            entry: None,
            label: "",
            layer: true,
            map: Some(chimera_core::name::SoundName::new("MMMMMMMMMMMMMMMM").unwrap()),
        });
    }
    let two = AlsoUses {
        first: p4,
        more: PartSet::EMPTY.with(PartId::ALL[4]),
        slot,
    };
    with_view(&two, &Choice::new(), |v| {
        assert_eq!(v.question, "P4 P5 ALSO USE SLOT 03");
        assert_eq!(v.options(), ["UPDATE ALL", "LEAVE"]);
    });
}

#[test]
fn prompt_overlay_fits_every_region_set() {
    for l in [PageLayout::CellGrid, PageLayout::BigViz, PageLayout::Matrix] {
        assert!(layout_regions(l).len() < MAX_REGIONS, "{l:?}");
        assert!(settings_regions(Some(l)).len() < MAX_REGIONS, "{l:?}");
    }
    assert!(settings_regions(None).len() < MAX_REGIONS);
}

/// SETTINGS › PROJECT.
fn project_list() -> ListAt {
    Location::settings_at(&[0], 0)
        .settings()
        .and_then(|s| s.list())
        .unwrap()
}

#[test]
fn naming_saves_into_what_it_renames() {
    let mut ui = UiState::new();
    ui.rename_for_test(project_list(), None, "  ");
    let at = ui.location();
    assert_eq!(at, project_list().location(), "NAMING opens on its list");
    tap(&mut ui, ButtonId::Edit);
    assert!(ui.naming().is_some(), "an empty name is refused");
    assert_eq!(
        ui.step_toast(0),
        ToastStep::Show(Line::new("NAME IS EMPTY"))
    );
    feed(&mut ui, turn(EncoderId::B, 2));
    tap(&mut ui, ButtonId::Edit);
    assert!(ui.naming().is_none());
    assert_eq!(ui.project().meta().name().as_str(), "B");
    assert_eq!(ui.location(), at);

    let p2 = PartId::ALL[1];
    ui.rename_for_test(project_list(), Some(p2), "PAD");
    feed(&mut ui, turn(EncoderId::C, 1));
    tap(&mut ui, ButtonId::Edit);
    assert_eq!(ui.project().part(p2).sound.name.as_str(), "PAD0");
    ui.rename_for_test(project_list(), Some(p2), "GONE");
    tap(&mut ui, ButtonId::Menu);
    assert!(ui.naming().is_none());
    assert_eq!(ui.project().part(p2).sound.name.as_str(), "PAD0");
    assert_eq!(ui.location(), at, "MENU cancels NAMING, not SETTINGS");
    ui.rename_for_test(project_list(), Some(p2), "GONE");
    tap(&mut ui, ButtonId::Seq);
    assert!(ui.naming().is_none(), "SEQ cancels it too");
    assert_eq!(ui.project().part(p2).sound.name.as_str(), "PAD0");
}

#[test]
fn naming_takes_the_list_band_and_the_legend() {
    let mut ui = UiState::new();
    tap(&mut ui, ButtonId::Menu);
    let mut fb = Fb::new();
    let perf = PerfStats::zero();
    let scope = scope_fixture();
    ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    let (list, footer) = (
        ui.drawn_key(RegionKind::List),
        ui.drawn_key(RegionKind::Footer),
    );
    ui.rename_for_test(
        ui.location().settings().and_then(|s| s.list()).unwrap(),
        None,
        "DUB-042",
    );
    ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    assert_ne!(ui.drawn_key(RegionKind::List), list);
    assert_ne!(ui.drawn_key(RegionKind::Footer), footer);
    let named = ui.drawn_key(RegionKind::List);
    feed(&mut ui, turn(EncoderId::A, -1));
    ui.render_dirty_with_scope(&mut fb, &perf, &scope);
    assert_ne!(ui.drawn_key(RegionKind::List), named, "the cursor redraws");
}

#[test]
fn naming_ends_the_breadcrumb_with_its_crumb() {
    let mut ui = UiState::new();
    ui.rename_for_test(project_list(), None, "DUB-042");
    let crumbs = ui.crumbs().unwrap();
    // The crumbs clear ORBIT's beat dot, so SETTINGS drops behind `..`;
    // without ORBIT there is no dot and room for it.
    let root = if cfg!(feature = "orbit") {
        ".."
    } else {
        "SETTINGS"
    };
    assert_eq!(crumbs.to_string(), format!("{root} › PROJECT › RENAME"));
    // Task 11's SAVE AS, the widest third crumb, ends it the same way.
    let mut save_as = Crumbs::of(&[0], PartId::ALL[0], SceneIdx::ALL[0]);
    save_as.push(Crumb::Name("SAVE AS"));
    assert_eq!(save_as.to_string(), format!("{root} › PROJECT › SAVE AS"));
    tap(&mut ui, ButtonId::Menu);
    let crumbs = ui.crumbs().map(|c| c.to_string());
    assert_eq!(crumbs.as_deref(), Some("SETTINGS › PROJECT"));
}

/// RELOAD's prompt has its own answers: its pill says what it does.
#[test]
fn the_reload_prompt_says_reload() {
    use chimera_core::ui::settings::prompt::ReloadAnswer;
    let p = Reload {
        part: PartId::ALL[1],
        slot: SlotId::ALL[2],
    };
    with_view(&p, &Choice::<ReloadAnswer>::new(), |v| {
        assert_eq!(v.question, "RELOAD P2 FROM SLOT 03?");
        assert_eq!(v.options(), ["SAVE PART FIRST", "RELOAD", "CANCEL"]);
    });
}
