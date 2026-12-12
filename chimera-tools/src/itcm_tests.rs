// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! check-itcm and tools/itcm-residents.txt (tools/test_check_itcm.py's
//! cases).

use super::*;

fn residents() -> BTreeMap<String, Resident> {
    let text = std::fs::read_to_string(repo::root().join("tools/itcm-residents.txt"))
        .expect("the file reads");
    load(&text).expect("the file loads")
}

/// `rust-nm -C` of a synth build: ITCM's bounds, its residents, and an
/// absolute symbol (a linker constant) whose value falls in the range.
const SYNTH: &str = "\
00000400 B __sitcm
00009e58 B __eitcm
00000400 b chimera_board::shared::ED
00000978 b chimera_board::shared::KITS
0000203c b chimera_board::shared::AUDIO
00007a7c b chimera_engine::dsp::drum::view::KIT_VIEW
00008a00 b chimera_board::shared::KNOBS
00009600 b chimera_board::shared::REGISTRY
00009d00 b chimera_board::shared::FORMANT
00008000 A AXI_MARGIN
08031000 T chimera_board::shared::take_audio
08031100 t chimera_board::shared::take_ui
080b9358 t <chimera_engine::dsp::drum::view::KitWriter>::publish_all
24000000 B chimera_board::shared::POOL_ARENA
         U some_undefined
";

#[test]
fn the_file_lists_the_eight() {
    let names: Vec<String> = residents().into_keys().collect();
    let expected = [
        "chimera_board::shared::AUDIO",
        "chimera_board::shared::ED",
        "chimera_board::shared::FORMANT",
        "chimera_board::shared::KITS",
        "chimera_board::shared::KNOBS",
        "chimera_board::shared::REGISTRY",
        "chimera_engine::dsp::drum::view::KIT_VIEW",
        "chimera_engine::part_eq::PART_EQS",
    ];
    assert_eq!(names, expected, "the eight residents");
}

#[test]
fn audio_is_three_snapshots_owned_by_take_audio() {
    let expected = Resident {
        type_name: "AudioShared".into(),
        count: 3,
        owner: Some("chimera_board::shared::take_audio".into()),
    };
    assert_eq!(
        residents().get("chimera_board::shared::AUDIO"),
        Some(&expected),
        "AUDIO's line"
    );
}

#[test]
fn the_eqs_are_one_owned_by_the_render_stub() {
    let expected = Resident {
        type_name: "PartEqs".into(),
        count: 1,
        owner: Some("<chimera_engine::instrument::Instrument>::part_eq".into()),
    };
    assert_eq!(
        residents().get("chimera_engine::part_eq::PART_EQS"),
        Some(&expected),
        "PART_EQS's line"
    );
}

#[test]
fn malformed_and_twice() {
    for bad in [
        "just_a_symbol\n",
        "a::B | T\n",
        "a::B | T | x3\n",
        "a::B | T | 0\n",
        "a::B | | 1\n",
    ] {
        assert!(load(bad).is_err(), "{bad}");
    }
    assert!(
        load("a::B | T | 1\na::B | T | 1\n").is_err_and(|error| error.contains("twice")),
        "twice"
    );
}

#[test]
fn a_synth_build_passes() {
    assert_eq!(judge(SYNTH, &residents()), Vec::<String>::new(), "clean");
}

#[test]
fn an_unlisted_symbol_fails() {
    let bad = judge(
        &format!("{SYNTH}00009000 b chimera_board::sd::DMA_BUF\n"),
        &residents(),
    );
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(bad[0].contains("DMA_BUF"), "{bad:?}");
}

#[test]
fn weak_and_other_kinds_in_range_fail() {
    for kind in "VWvwRrTtCSG?".chars() {
        let bad = judge(&format!("{SYNTH}00009000 {kind} sneaky\n"), &residents());
        assert_eq!(bad.len(), 1, "{kind}: {bad:?}");
        assert!(bad[0].contains("sneaky"), "{kind}: {bad:?}");
    }
}

#[test]
fn audio_missing_where_the_synth_is_linked_fails() {
    let moved = SYNTH.replace(
        "0000203c b chimera_board::shared::AUDIO",
        "24048388 b chimera_board::shared::AUDIO",
    );
    let bad = judge(&moved, &residents());
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(bad[0].contains("AUDIO"), "{bad:?}");
}

#[test]
fn the_range_comes_from_the_elf() {
    // Past `__eitcm` is not ITCM's state: not judged.
    assert_eq!(
        judge(&format!("{SYNTH}0000a000 b beyond\n"), &residents()),
        Vec::<String>::new(),
        "beyond"
    );
    // A wider `.itcm` takes it in, and it fails.
    let wide = SYNTH.replace("00009e58 B __eitcm", "0000b000 B __eitcm");
    assert_eq!(
        judge(&format!("{wide}0000a000 b beyond\n"), &residents()).len(),
        1,
        "wider"
    );
}

#[test]
fn any_resident_moved_out_fails() {
    for name in ["ED", "KITS", "AUDIO"] {
        let suffix = format!("b chimera_board::shared::{name}");
        let kept: String = SYNTH
            .lines()
            .filter(|line| !line.ends_with(&suffix))
            .map(|line| format!("{line}\n"))
            .collect();
        let moved = kept.replace(
            "24000000 B chimera_board::shared::POOL_ARENA",
            &format!("24000000 B chimera_board::shared::POOL_ARENA\n24001000 b chimera_board::shared::{name}"),
        );
        let bad = judge(&moved, &residents());
        assert!(
            bad.iter().any(|fault| fault.contains(name)),
            "{name}: {bad:?}"
        );
    }
    let moved = SYNTH.replace("00007a7c b chimera_engine", "24007a7c b chimera_engine");
    assert!(
        judge(&moved, &residents())
            .iter()
            .any(|fault| fault.contains("KIT_VIEW")),
        "KIT_VIEW"
    );
}

#[test]
fn a_resident_gone_where_its_owner_is_linked_fails() {
    let gone = SYNTH.replace("00000978 b chimera_board::shared::KITS\n", "");
    let bad = judge(&gone, &residents());
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(bad[0].contains("take_ui"), "{bad:?}");
}

#[test]
fn a_malformed_nm_line_fails() {
    for junk in [
        "zzzz b broken\n",
        "00009000 bB two_letter_kind\n",
        "lonely\n",
        "         T no_address\n",
    ] {
        let bad = judge(&format!("{SYNTH}{junk}"), &residents());
        assert_eq!(bad.len(), 1, "{junk}: {bad:?}");
        assert!(bad[0].contains("unreadable"), "{junk}: {bad:?}");
    }
}

#[test]
fn no_bounds_fails() {
    let bad = judge(&SYNTH.replace("00000400 B __sitcm\n", ""), &residents());
    assert!(bad.iter().any(|fault| fault.contains("__sitcm")), "{bad:?}");
}
