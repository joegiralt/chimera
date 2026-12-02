// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `KitVariety` record (ADR 0372): each pad's VARIETY and KIT
//! VARIETY, written only when a kit varies, so a kit that doesn't writes
//! 0.4.0's bytes.

mod common;

use chimera_core::dsp::drum::types::{Kit, KitVariety, PadId, Variety};
use chimera_core::project::{PartId, Project};
use chimera_core::storage::{FileError, RecordTag};
use chimera_midi::value::U7;
use common::codec_util::{decode_project_lossy, fix_crc, record_offsets};
use common::project::{decode, encode};

const TAG: u16 = 0x0026;

fn pad(number: u8) -> PadId {
    PadId::new(number - 1).unwrap()
}

fn variety(amount: u8) -> Variety {
    Variety::new(U7::new(amount).unwrap())
}

/// Each `TAG` record: its offset and payload.
fn records(file: &[u8]) -> Vec<(usize, Vec<u8>)> {
    let offs = record_offsets(file);
    offs[..offs.len() - 1]
        .iter()
        .filter(|&&at| u16::from_le_bytes([file[at], file[at + 1]]) == TAG)
        .map(|&at| {
            let len = usize::from(u16::from_le_bytes([file[at + 2], file[at + 3]]));
            (at, file[at + 4..at + 4 + len].to_vec())
        })
        .collect()
}

/// Part 2: pads 1 and 8 vary, KIT at 150 %; Part 5: the pads at 0, KIT 0.
fn varied() -> Box<Project> {
    let (mut project, _) = Project::boxed();
    let kit = project.kit_mut(PartId::ALL[1]);
    kit.pad_mut(pad(1)).set_variety(variety(96));
    kit.pad_mut(pad(8)).set_variety(variety(127));
    kit.set_variety(KitVariety::new(150).unwrap());
    project.kit_mut(PartId::ALL[4]).set_variety(KitVariety::OFF);
    project
}

#[test]
fn the_record_is_not_critical_and_after_the_pad_sounds() {
    assert_eq!(RecordTag::KitVariety.code(), TAG);
    assert_eq!(RecordTag::from_code(TAG), Some(RecordTag::KitVariety));
    assert_eq!(TAG & 0x8000, 0, "not critical: 0.4.0 skips it");
    let file = encode(&varied());
    let recs = records(&file);
    assert_eq!(recs.len(), 2, "Parts 2 and 5 vary; the rest write none");
    let mut want = [0u8; 13];
    want[0] = 96;
    want[7] = 127;
    want[12] = 150;
    assert_eq!(recs[0].1, want);
    let mut off = [0u8; 13];
    off[12] = 0;
    assert_eq!(recs[1].1, off);
    // After the Part's last `KitSound` (0x0025).
    let offs = record_offsets(&file);
    let before = offs
        .iter()
        .take_while(|&&at| at < recs[0].0)
        .last()
        .unwrap();
    assert_eq!(
        u16::from_le_bytes([file[*before], file[before + 1]]),
        0x0025
    );
}

#[test]
fn a_kit_that_doesnt_vary_writes_0_4_0s_bytes() {
    let (plain, _) = Project::boxed();
    assert!(records(&encode(&plain)).is_empty());
}

#[test]
fn a_varied_kit_round_trips_byte_exact() {
    let project = varied();
    let file = encode(&project);
    let (mut back, _) = Project::boxed();
    assert!(!decode_project_lossy(&file, &mut back).unwrap());
    for id in PartId::ALL {
        assert_eq!(back.kit(id), project.kit(id), "Part {}", id.index());
    }
    assert_eq!(encode(&back), file);
}

/// A file without the record (0.4.0's) loads every pad at 0 and KIT at
/// 100 %, over whatever the target held, and reads Saved.
#[test]
fn a_file_without_it_loads_today_s_sound() {
    let (plain, _) = Project::boxed();
    let file = encode(&plain);
    let mut dirty = varied();
    assert!(!decode_project_lossy(&file, &mut dirty).unwrap());
    for id in PartId::ALL {
        let kit = dirty.kit(id);
        assert_eq!(kit.variety(), KitVariety::DEFAULT);
        assert!(
            PadId::ALL
                .into_iter()
                .all(|each| kit.pad(each).variety() == Variety::ZERO)
        );
        assert_eq!(*kit, Kit::DEFAULT);
    }
}

fn patched(file: &[u8], at: usize, value: u8) -> Vec<u8> {
    let mut out = file.to_vec();
    let (rec, _) = records(file)[0];
    out[rec + 4 + at] = value;
    fix_crc(&mut out);
    out
}

#[test]
fn out_of_range_values_clamp_and_read_lossy() {
    let file = encode(&varied());
    let (mut back, _) = Project::boxed();
    assert!(decode_project_lossy(&patched(&file, 3, 200), &mut back).unwrap());
    let kit = back.kit(PartId::ALL[1]);
    assert_eq!(kit.pad(pad(4)).variety(), Variety::new(U7::MAX));
    let (mut back, _) = Project::boxed();
    assert!(decode_project_lossy(&patched(&file, 12, 250), &mut back).unwrap());
    assert_eq!(back.kit(PartId::ALL[1]).variety(), KitVariety::MAX);
}

#[test]
fn a_wrong_length_is_bounds_and_a_second_is_corrupt() {
    let file = encode(&varied());
    let (at, payload) = records(&file)[0].clone();
    let end = at + 4 + payload.len();
    let mut short = file.clone();
    short.drain(end - 1..end);
    short[at + 2..at + 4].copy_from_slice(&((payload.len() - 1) as u16).to_le_bytes());
    fix_crc(&mut short);
    let (mut back, _) = Project::boxed();
    assert_eq!(decode(&short, &mut back), Err(FileError::Bounds));
    let mut twice = file.clone();
    let rec = file[at..end].to_vec();
    twice.splice(end..end, rec);
    fix_crc(&mut twice);
    assert_eq!(decode(&twice, &mut back), Err(FileError::Corrupt));
}

/// A `KitVariety` before its Part's `Kit` is `Corrupt`: the kit's read
/// would undo it.
#[test]
fn before_its_kit_is_corrupt() {
    let file = encode(&varied());
    let (at, payload) = records(&file)[0].clone();
    let end = at + 4 + payload.len();
    let rec = file[at..end].to_vec();
    let offs = record_offsets(&file);
    let kit_at = *offs
        .iter()
        .filter(|&&off| off < at && u16::from_le_bytes([file[off], file[off + 1]]) == 0x0024)
        .last()
        .unwrap();
    let mut moved = file.clone();
    moved.drain(at..end);
    moved.splice(kit_at..kit_at, rec);
    fix_crc(&mut moved);
    let (mut back, _) = Project::boxed();
    assert_eq!(decode(&moved, &mut back), Err(FileError::Corrupt));
}

/// KIT VARIETY's cell writes the whole percent at or under it, held to
/// 0..=200.
#[test]
fn the_kit_cell_holds_its_percent() {
    assert_eq!(KitVariety::of_cell(150.7).percent(), 150);
    assert_eq!(KitVariety::of_cell(0.0).percent(), 0);
    assert_eq!(KitVariety::of_cell(-3.0).percent(), 0);
    assert_eq!(KitVariety::of_cell(200.0).percent(), 200);
    assert_eq!(KitVariety::of_cell(999.0).percent(), 200);
}
