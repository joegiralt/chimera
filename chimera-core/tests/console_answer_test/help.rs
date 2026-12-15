// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn help_lists_the_table_in_order() {
    let mut u = Fake::new();
    let mut want = String::from("chimera console 4\n");
    for c in Command::ALL {
        want += &format!("{:<8}{}\n", c.name(), c.about());
    }
    want += "OK\n";
    assert_eq!(ask(&mut u, "help\n"), want);
}

#[cfg(all(feature = "card-put", not(feature = "fault-inject")))]
#[test]
fn help_is_the_specs_text() {
    let mut u = Fake::new();
    assert_eq!(
        ask(&mut u, "help\n"),
        "chimera console 4\n\
         help    this list\n\
         status  firmware, project, Part and where the UI is\n\
         stats   AUDIO LOAD and the UI loop's time\n\
         bench   the bench's numbers (bench builds)\n\
         card    SD speed and streams, a chord playing; clean (bench builds)\n\
         shot    the screen in THEME's colours; shot raw: canonical\n\
         dfu     restart into the ROM loader for just flash\n\
         sweep   the lost-cluster sweep at the next boot: restarts into it\n\
         flash   flash controller and bank 2, read only\n\
         bank2   bank 2: its state; bank2 install: the staged file into it\n\
         bank1   bank1 install <size> <crc32>: /CHIMERA.BIN into bank 1\n\
         key     B1-B6 MENU MINUS PLUS MIX EDIT SEQ PUSH1-6, A+B [hold_ms]\n\
         turn    <encoder 1-6> <delta -64..64>: detents at a hand's pace\n\
         ed      editor protocol\n\
         ls      files and sizes in PROJECTS; ls tapes|sounds|maps: theirs\n\
         put     a project, Sound or source: <path> <size> <crc32> [--over]\n\
         rm      a Sound, map, tuning or TAPE source, by its /CHIMERA/ path\n\
         get     base64 of a pair: /CHIMERA/SOUNDS/S####### or MAPS/<stem>\n\
         OK\n"
    );
}

#[test]
fn each_refusal_is_one_err_line() {
    let mut u = Fake::new();
    assert_eq!(
        ask(&mut u, "frob\n"),
        "ERR unknown command frob, try help\n"
    );
    assert_eq!(
        ask(&mut u, "abcdefghijklmnopqrstuvwxyz\n"),
        "ERR unknown command abcdefghijklmnop, try help\n"
    );
    assert_eq!(
        ask(&mut u, "status now\n"),
        "ERR status takes no arguments\n"
    );
    assert_eq!(ask(&mut u, "shot x\n"), "ERR shot takes raw or nothing\n");
    assert_eq!(
        ask(&mut u, &format!("{}\n", "y".repeat(65))),
        "ERR line too long, 64 max\n"
    );
}

#[test]
fn none_from_the_unit_is_one_err_line() {
    let mut u = Fake::new();
    assert_eq!(ask(&mut u, "stats\n"), "ERR stats is not in this build\n");
    assert_eq!(ask(&mut u, "bench\n"), "ERR bench is not in this build\n");
    assert_eq!(ask(&mut u, "card\n"), "ERR card is not in this build\n");
}
