// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `put` and `get` against a unit that speaks them
//! (tools/test_chimera_usb.py's cases for the folders this tool takes).

use super::Exit;
use super::fake::{PutScript, answers, put_unit, run_tool};
use super::files::{self, CardPath, PUT_CHUNK, PUT_LINE, PutError};
use super::link::{BUSY_WAIT, Conn, Lost, Target, retry_busy};
use super::wire::{base64_decode, base64_encode, crc32};
use crate::testdir::TestDir;
use std::time::{Duration, Instant};

fn pattern(len: usize, step: usize) -> Vec<u8> {
    (0..len)
        .map(|idx| u8::try_from(idx * step % 251).expect("under 251"))
        .collect()
}

#[test]
fn put_sends_size_crc_and_the_data_once() {
    let dir = TestDir::new("usb-put-once");
    let data = pattern(130_000, 7);
    let local = dir.write_bytes("AVRIL14.A", &data);
    let (unit, got) = put_unit(PutScript::default());
    let ran = run_tool(
        &["put", &local, "/CHIMERA/PROJECTS/P0000014.A"],
        &unit.target,
        &[],
    );
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(got.lock().expect("the lock").data, data, "the bytes");
    let head = format!(
        "put /CHIMERA/PROJECTS/P0000014.A 130000 {:08x}",
        crc32(&data)
    );
    assert_eq!(unit.requests()[0], head.as_bytes(), "size and CRC");
    assert_eq!(unit.count(b"put "), 1, "once");
    assert_eq!(
        ran.out, b"/CHIMERA/PROJECTS/P0000014.A 130000\n",
        "what went where"
    );
    assert!(
        ran.err_text().contains("100% 130000 of 130000 bytes"),
        "{}",
        ran.err_text()
    );
    assert!(ran.err_text().starts_with("\rput: "), "progress");
}

#[test]
fn a_remote_directory_takes_the_local_name() {
    let dir = TestDir::new("usb-put-dir");
    let local = dir.write("avril14.a", "abc");
    let (unit, _) = put_unit(PutScript::default());
    let ran = run_tool(&["put", &local, "/CHIMERA/PROJECTS/"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert!(
        unit.requests()[0].starts_with(b"put /CHIMERA/PROJECTS/AVRIL14.A 3 "),
        "upper case"
    );
}

fn get_answer(data: &[u8], crc: u32) -> Vec<u8> {
    let lines: String = data
        .chunks(48)
        .map(|chunk| format!("{}\n", base64_encode(chunk)))
        .collect();
    format!("GET {}\n{lines}CRC {crc:08x}\nOK\n", data.len()).into_bytes()
}

#[test]
fn get_writes_the_file_checked() {
    let dir = TestDir::new("usb-get");
    let data = pattern(300, 13);
    let out = dir.path().join("bass.a").to_string_lossy().into_owned();
    let answer = get_answer(&data, crc32(&data));
    let unit = answers(&[("get /CHIMERA/SOUNDS/S0000002.A", &answer)]);
    let ran = run_tool(
        &["get", "/CHIMERA/SOUNDS/S0000002.A", &out],
        &unit.target,
        &[],
    );
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(std::fs::read(&out).expect("written"), data, "the bytes");
    assert_eq!(
        ran.out,
        format!("{out} 300\n").as_bytes(),
        "where and how much"
    );
    // Never over a file already there.
    let again = run_tool(
        &["get", "/CHIMERA/SOUNDS/S0000002.A", &out],
        &unit.target,
        &[],
    );
    assert_eq!(again.exit, Exit::Failed, "not overwritten");
    assert!(
        again.err_text().contains("File exists"),
        "{}",
        again.err_text()
    );
}

#[test]
fn get_refuses_a_damaged_file_and_passes_an_err() {
    let dir = TestDir::new("usb-get-bad");
    let out = dir.path().join("bad.a").to_string_lossy().into_owned();
    let bad = get_answer(&[b'x'; 60], 1);
    let unit = answers(&[
        ("get /CHIMERA/SOUNDS/A", &bad),
        ("get /CHIMERA/SOUNDS/B", b"ERR get: not found\n"),
    ]);
    let damaged = run_tool(&["get", "/CHIMERA/SOUNDS/A", &out], &unit.target, &[]);
    assert_eq!(damaged.exit, Exit::Failed, "damaged");
    assert!(
        damaged.err_text().contains("damaged"),
        "{}",
        damaged.err_text()
    );
    let missing = run_tool(&["get", "/CHIMERA/SOUNDS/B", &out], &unit.target, &[]);
    assert_eq!(missing.exit, Exit::Failed, "ERR");
    assert!(
        missing.err_text().contains("ERR get: not found"),
        "{}",
        missing.err_text()
    );
    assert!(!std::path::Path::new(&out).exists(), "nothing written");
}

#[test]
fn get_with_no_local_file_prints_the_answer() {
    let unit = answers(&[("get /CHIMERA/BENCH/BEDS.CHK", b"GET 0\nCRC 00000000\nOK\n")]);
    let ran = run_tool(&["get", "/CHIMERA/BENCH/BEDS.CHK"], &unit.target, &[]);
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, &b"GET 0\nCRC 00000000\n"[..]),
        "as it is"
    );
}

#[test]
fn an_empty_file_puts() {
    let dir = TestDir::new("usb-put-empty");
    let local = dir.write("E.A", "");
    let (unit, _) = put_unit(PutScript::default());
    let ran = run_tool(&["put", &local, "/CHIMERA/PROJECTS/E.A"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(
        unit.requests(),
        [b"put /CHIMERA/PROJECTS/E.A 0 00000000"],
        "no data lines"
    );
}

#[test]
fn a_refusal_before_ready_sends_no_data() {
    let dir = TestDir::new("usb-put-refused");
    let local = dir.write_bytes("S.A", &[b'x'; 1000]);
    let (unit, _) = put_unit(PutScript {
        refuse: Some(b"ERR put: would leave under 1 MiB free\n".to_vec()),
        ..PutScript::default()
    });
    let ran = run_tool(&["put", &local, "/CHIMERA/SOUNDS/S.A"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Failed, "refused");
    assert!(
        ran.err_text()
            .contains("ERR put: would leave under 1 MiB free"),
        "{}",
        ran.err_text()
    );
    assert_eq!(unit.requests().len(), 1, "no data, no retry");
}

#[test]
fn an_err_after_the_data_fails_without_retry() {
    let dir = TestDir::new("usb-put-err-after");
    let local = dir.write_bytes("S.A", &[b'y'; 5000]);
    let (unit, _) = put_unit(PutScript {
        after: Some(b"ERR put: CARD TIMEOUT\n".to_vec()),
        ..PutScript::default()
    });
    let ran = run_tool(&["put", &local, "/CHIMERA/SOUNDS/S.A"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Failed, "ERR");
    assert!(
        ran.err_text().ends_with("ERR put: CARD TIMEOUT\n"),
        "{}",
        ran.err_text()
    );
    assert_eq!(unit.count(b"put "), 1, "never retried");
}

#[test]
fn a_file_over_the_limit_is_refused_here() {
    let dir = TestDir::new("usb-put-big");
    let local = dir.write_bytes("BIG.A", &vec![0; (1 << 20) + 1]);
    let (unit, _) = put_unit(PutScript::default());
    let ran = run_tool(&["put", &local, "/CHIMERA/SOUNDS/BIG.A"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Failed, "too big");
    assert!(
        ran.err_text().contains("put takes at most 1048576"),
        "{}",
        ran.err_text()
    );
    assert!(unit.requests().is_empty(), "nothing sent");
}

#[test]
fn a_missing_local_file_fails() {
    let dir = TestDir::new("usb-put-missing");
    let local = dir.path().join("NOPE.A").to_string_lossy().into_owned();
    let ran = run_tool(&["put", &local, "/CHIMERA/SOUNDS/"], "tcp:127.0.0.1:9", &[]);
    assert_eq!(ran.exit, Exit::Failed, "no file");
    assert_eq!(
        ran.err_text(),
        format!("put: {local}: No such file or directory\n"),
        "its reason"
    );
}

#[test]
fn silence_after_the_data_is_no_answer() {
    let (unit, _) = put_unit(PutScript {
        silent: true,
        ..PutScript::default()
    });
    let port: u16 = unit
        .target
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok())
        .expect("a port");
    let mut conn = Conn::open(&Target::Tcp {
        host: "127.0.0.1".to_owned(),
        port,
    })
    .expect("the unit");
    let remote = CardPath::user("/CHIMERA/SOUNDS/Z.A").expect("ours");
    let got = files::put(
        &mut conn,
        &[b'z'; 100],
        &remote,
        files::Overwrite::Keep,
        Duration::from_millis(300),
        &mut |_, _| {},
    );
    assert_eq!(got, Err(PutError::Lost(Lost::NoAnswer)), "silence");
}

#[test]
fn lines_carry_48_bytes_in_base64() {
    let data = pattern(1000, 31);
    let lines = files::put_lines(&data);
    assert!(
        lines
            .iter()
            .all(|line| line.len() <= 65 && line.ends_with(b"\n")),
        "64 characters and a newline"
    );
    let back: Vec<u8> = lines
        .iter()
        .flat_map(|line| base64_decode(line).expect("base64"))
        .collect();
    assert_eq!(back, data, "round trip");
    assert_eq!(PUT_LINE, 48, "48 bytes a line");
}

#[test]
fn a_source_goes_in_chunks_each_ended_and_acked() {
    let dir = TestDir::new("usb-put-source");
    let data = pattern(600_000, 13);
    let local = dir.write_bytes("0BADF00D.SRC", &data);
    let (unit, got) = put_unit(PutScript::default());
    let ran = run_tool(&["put", &local, "/CHIMERA/TAPES/"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    let got = got.lock().expect("the lock");
    assert_eq!(got.data, data, "the bytes");
    let head = format!(
        "put /CHIMERA/TAPES/0BADF00D.SRC 600000 {:08x}",
        crc32(&data)
    );
    assert_eq!(unit.requests()[0], head.as_bytes(), "the CRC-named source");
    let ends: Vec<Vec<u8>> = data
        .chunks(PUT_CHUNK)
        .map(|chunk| format!("end {:08x}", crc32(chunk)).into_bytes())
        .collect();
    assert_eq!(got.ends, ends, "each chunk ended by its CRC");
    assert_eq!(got.ends.len(), 3, "three chunks");
    assert_eq!(ran.out, b"/CHIMERA/TAPES/0BADF00D.SRC 600000\n", "where");
    assert!(
        ran.err_text().contains("100% 600000 of 600000 bytes"),
        "{}",
        ran.err_text()
    );
}

#[test]
fn put_beds_path() {
    let dir = TestDir::new("usb-put-beds");
    let data = pattern(5000, 11);
    let local = dir.write_bytes("BEDS.CHK", &data);
    let (unit, got) = put_unit(PutScript::default());
    let ran = run_tool(&["put", &local, "/CHIMERA/BENCH/"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    let got = got.lock().expect("the lock");
    assert_eq!(got.data, data, "the bytes");
    let head = format!("put /CHIMERA/BENCH/BEDS.CHK 5000 {:08x}", crc32(&data));
    assert_eq!(unit.requests()[0], head.as_bytes(), "the table's path");
    assert!(got.ends.is_empty(), "a whole file, not chunks");
    assert_eq!(ran.out, b"/CHIMERA/BENCH/BEDS.CHK 5000\n", "where");
}

#[test]
fn a_beds_table_over_9_kib_is_refused_before_sending() {
    let dir = TestDir::new("usb-put-beds-big");
    let local = dir.write_bytes("BEDS.CHK", &vec![0; 9 * 1024 + 1]);
    let (unit, _) = put_unit(PutScript::default());
    let ran = run_tool(
        &["put", &local, "/CHIMERA/BENCH/BEDS.CHK"],
        &unit.target,
        &[],
    );
    assert_eq!(ran.exit, Exit::Failed, "too big");
    assert!(
        ran.err_text().contains("put takes at most 9216"),
        "{}",
        ran.err_text()
    );
    assert!(unit.requests().is_empty(), "nothing sent");
}

#[test]
fn a_project_never_takes_the_source_protocol() {
    let dir = TestDir::new("usb-put-project");
    let local = dir.write_bytes("P.A", &vec![0; 300_000]);
    let (unit, got) = put_unit(PutScript::default());
    let ran = run_tool(
        &["put", &local, "/CHIMERA/PROJECTS/P0000001.A"],
        &unit.target,
        &[],
    );
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert!(got.lock().expect("the lock").ends.is_empty(), "no chunks");
    assert_eq!(unit.count(b"end "), 0, "no ends");
}

#[test]
fn a_source_on_the_card_answers_present_and_sends_nothing() {
    let dir = TestDir::new("usb-put-present");
    let local = dir.write_bytes("0BADF00D.SRC", &[b's'; 5000]);
    let (unit, _) = put_unit(PutScript {
        present: true,
        ..PutScript::default()
    });
    let ran = run_tool(&["put", &local, "/CHIMERA/TAPES/"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(
        ran.out, b"/CHIMERA/TAPES/0BADF00D.SRC 5000 PRESENT\n",
        "present"
    );
    assert_eq!(unit.requests().len(), 1, "no data");
}

#[test]
fn a_refused_chunk_stops_the_put_without_retry() {
    let dir = TestDir::new("usb-put-bad-chunk");
    let local = dir.write_bytes("0BADF00D.SRC", &vec![0; 600_000]);
    let (unit, got) = put_unit(PutScript {
        bad_chunk: Some(2),
        ..PutScript::default()
    });
    let ran = run_tool(&["put", &local, "/CHIMERA/TAPES/"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Failed, "refused");
    assert!(
        ran.err_text().ends_with("ERR put: chunk\n"),
        "{}",
        ran.err_text()
    );
    assert_eq!(
        got.lock().expect("the lock").ends.len(),
        2,
        "no third chunk"
    );
    assert_eq!(unit.count(b"put "), 1, "never retried");
}

#[test]
fn busy_is_retried() {
    let dir = TestDir::new("usb-put-busy");
    let local = dir.write_bytes("S.A", &[b'q'; 300]);
    let (unit, got) = put_unit(PutScript {
        busy: 2,
        ..PutScript::default()
    });
    let started = Instant::now();
    let ran = run_tool(
        &["put", &local, "/CHIMERA/SOUNDS/S0000003.A"],
        &unit.target,
        &[],
    );
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(unit.count(b"put "), 3, "two busy, then in");
    assert_eq!(
        got.lock().expect("the lock").data,
        [b'q'; 300],
        "the bytes once"
    );
    assert!(started.elapsed() >= BUSY_WAIT * 3, "200 ms, doubling");
}

#[test]
fn busy_gives_up_after_five_tries() {
    let (unit, _) = put_unit(PutScript {
        busy: 9,
        ..PutScript::default()
    });
    let port: u16 = unit
        .target
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok())
        .expect("a port");
    let mut conn = Conn::open(&Target::Tcp {
        host: "127.0.0.1".to_owned(),
        port,
    })
    .expect("the unit");
    let remote = CardPath::user("/CHIMERA/SOUNDS/S0000003.A").expect("ours");
    let got = retry_busy(|| {
        files::put(
            &mut conn,
            &[b'q'; 30],
            &remote,
            files::Overwrite::Keep,
            files::PUT_WAIT,
            &mut |_, _| {},
        )
    });
    assert_eq!(
        got,
        Ok(files::Stored::Refused(b"ERR busy".to_vec())),
        "still busy"
    );
    assert_eq!(unit.count(b"put "), 5, "five tries");
}

#[test]
fn a_sound_takes_the_top_user_id_plus_one() {
    let dir = TestDir::new("usb-put-sound");
    let local = dir.write_bytes("bass.snd", &[b's'; 200]);
    let listing = b"S0000002.A 200\nS0000007.B 200\nS0000007.A 200\nS9000001.A 200\nREADME 2\nOK\n";
    let (unit, _) = put_unit(PutScript {
        listing: Some(listing.to_vec()),
        ..PutScript::default()
    });
    let ran = run_tool(&["put", &local, "/chimera/sounds/"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(unit.requests()[0], b"ls sounds", "listed first");
    assert!(
        unit.requests()[1].starts_with(b"put /CHIMERA/SOUNDS/S0000008.A 200 "),
        "{:?}",
        unit.requests()
    );
    assert_eq!(ran.out, b"/CHIMERA/SOUNDS/S0000008.A 200\n", "the new id");
}

#[test]
fn a_sound_onto_an_empty_card_is_the_first_id() {
    let dir = TestDir::new("usb-put-first-sound");
    let local = dir.write_bytes("bass.snd", &[b's'; 20]);
    let (unit, _) = put_unit(PutScript {
        listing: Some(b"ERR ls: FILE NOT FOUND\n".to_vec()),
        ..PutScript::default()
    });
    let ran = run_tool(&["put", &local, "/CHIMERA/SOUNDS/"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert!(
        unit.requests()[1].starts_with(b"put /CHIMERA/SOUNDS/S0000001.A 20 "),
        "{:?}",
        unit.requests()
    );
}

#[test]
fn over_replaces_a_sound() {
    let dir = TestDir::new("usb-put-over");
    let local = dir.write_bytes("S0000004.A", &[b'o'; 10]);
    let (unit, _) = put_unit(PutScript::default());
    let ran = run_tool(
        &["put", &local, "/CHIMERA/SOUNDS/S0000004.A", "--over"],
        &unit.target,
        &[],
    );
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    let head = format!(
        "put /CHIMERA/SOUNDS/S0000004.A 10 {:08x} --over",
        crc32(&[b'o'; 10])
    );
    assert_eq!(unit.requests()[0], head.as_bytes(), "--over on the line");
}
