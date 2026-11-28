// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The spec's seeded model: stores, uses, purges, voices and passes with
/// the sounding mask flipping. After each step every live source reads
/// its own bytes, free is the gap and the meter's parts sum to used;
/// every voice played its own source's bytes, waiting two blocks at most.
#[test]
fn seeded_model_with_flipping_sounding() {
    let (mut p, _) = Project::boxed();
    let mut au = Audio::of(&p);
    let mut held: Vec<SourceRef> = Vec::new();
    let mut of: Vec<SourceRef> = Vec::new();
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut rnd = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut next = 0x7000;
    let mut moves = 0;
    for _ in 0..3000 {
        match rnd(8) {
            0 => {
                next += 1;
                let r = sref(next, 200 + rnd(3000) as u32);
                if p.source_store(r, &audio(r)).is_ok() {
                    held.push(r);
                }
            }
            1 if !held.is_empty() && p.pool().first_free().is_some() => {
                let r = held[rnd(held.len() as u64) as usize];
                tape_sound(&mut p, "USE", r);
            }
            2 => {
                p.purge_unused_sources(p.pool().table().sounding());
            }
            3 if !held.is_empty() => {
                let r = held[rnd(held.len() as u64) as usize];
                let id = p.pool().find_source(r).unwrap();
                au.note_on(id, audio(r).len().min(BLOCK * (1 + rnd(6) as usize)));
                of.push(r);
            }
            4 => {
                let before = pending(&p);
                pass(&mut p, &mut au);
                if pending(&p) < before {
                    moves += 1;
                }
            }
            5 => {
                let s = SlotId::ALL[40 + rnd(80) as usize];
                if p.users(s).is_empty() {
                    let _ = p.pool_clear(s);
                }
            }
            _ => au.blocks(1 + rnd(4) as usize),
        }
        held.retain(|r| p.pool().find_source(*r).is_some());
        {
            let v = au.tok.begin_block();
            for r in &held {
                let id = p.pool().find_source(*r).unwrap();
                assert_eq!(v.bytes(id), Some(&audio(*r)[..]), "{r:?}");
            }
        }
        let pool = p.pool();
        let (snd, src, pend) = pool.split();
        assert_eq!(snd + src + pend, pool.used());
        assert_eq!(
            pool.free().bytes() as usize,
            ARENA_BYTES - pool.used().bytes() as usize
        );
    }
    assert!(moves > 10, "{moves} compactions");
    for (v, r) in au.voices.iter().zip(&of) {
        assert!(v.held <= 2, "held {} blocks", v.held);
        assert_eq!(v.out, audio(*r)[..v.out.len()], "{r:?}");
    }
}
