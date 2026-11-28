// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn store_sounding_is_read() {
    let t: &'static SourceTable = Box::leak(Box::new(SourceTable::new()));
    let mut tok = t.reader().expect("one reader");
    assert!(t.reader().is_none(), "only one");
    assert_eq!(t.sounding(), 0);
    for m in [1, 0x8000_0001, u32::MAX, 0] {
        tok.store_sounding(m);
        assert_eq!(t.sounding(), m);
    }
}

#[test]
fn gate_view_bytes_none_while_moving() {
    let (mut p, _) = Project::boxed();
    let (a, b) = (sref(1, 1000), sref(2, 2000));
    let (ia, ib) = (store(&mut p, a), store(&mut p, b));
    let table = p.pool().table();
    let mut tok = table.reader().unwrap();
    {
        let open = tok.begin_block();
        assert_eq!(open.bytes(ia), Some(&audio(a)[..]));
        assert_eq!(open.bytes(ib), Some(&audio(b)[..]));
    }
    let e = table.close_gate_for_test(ia.bit());
    assert_eq!(table.wait_for_test(e, || false), Answer::TimedOut);
    {
        let v = tok.begin_block();
        assert_eq!(v.bytes(ia), None);
        assert!(v.moving(ia));
        assert_eq!(v.bytes(ib), Some(&audio(b)[..]));
    }
    assert_eq!(table.wait_for_test(e, || false), Answer::Acked);
    table.open_gate_for_test();
    assert_eq!(tok.begin_block().bytes(ia), Some(&audio(a)[..]));
    // An empty row reads nothing.
    assert_eq!(tok.begin_block().bytes(SourceId::ALL[31]), None);

    // A voice on a moving id: the block nacks and reads on.
    tok.store_sounding(ia.bit());
    let e = table.close_gate_for_test(ia.bit());
    assert_eq!(tok.begin_block().bytes(ia), Some(&audio(a)[..]));
    assert_eq!(table.wait_for_test(e, || false), Answer::Nacked);
    table.open_gate_for_test();
}

#[test]
#[should_panic(expected = "one arena")]
fn a_table_serves_one_arena() {
    let t = SourceTable::new();
    let mut a = [0u8; 4];
    let mut b = [0u8; 4];
    t.attach_for_test(a.as_mut_ptr());
    t.attach_for_test(b.as_mut_ptr());
}
