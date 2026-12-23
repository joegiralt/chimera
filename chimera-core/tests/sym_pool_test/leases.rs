// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn other_models_keep_eight_voices() {
    for mode in [
        ResonatorMode::String,
        ResonatorMode::Bowed,
        ResonatorMode::Modal,
    ] {
        let mut s = Stage::new(&[(modal(mode), PartMode::Poly)]);
        for n in 0..MAX_VOICES as u8 {
            s.on(0, 60 + n);
        }
        for _ in 0..4 {
            s.block();
        }
        let slots = s.inst.allocator().slots();
        assert!(
            slots
                .iter()
                .all(|v| v.held() && v.part() == Some(PartId::ALL[0])),
            "{mode:?}: eight notes booked"
        );
        assert_eq!(s.inst.active(), [true; MAX_VOICES], "{mode:?}: eight sound");
        assert!(
            s.inst
                .slot_kinds()
                .iter()
                .all(|&k| k == SlotKind::Modal(mode)),
            "{mode:?}"
        );
        assert!(peak(s.inst.part_bus(0)) > 0.0, "{mode:?}: the bus sounds");
        assert_eq!(s.inst.sym().free(), SYM_SLOTS, "{mode:?}: no slot taken");
    }
}

#[test]
fn four_sympathetic_notes_sound_as_alone() {
    let notes = [48, 55, 60, 67];
    let mut s = Stage::new(&vec![(sym(), PartMode::Poly); 4]);
    for (part, &n) in notes.iter().enumerate() {
        s.on(part, n);
    }
    let mut buses = vec![Vec::new(); 4];
    for _ in 0..16 {
        s.block();
        for (part, bus) in buses.iter_mut().enumerate() {
            bus.push(s.bus(part));
        }
    }
    assert_eq!(s.inst.sym().lent(), 4);
    for (part, &n) in notes.iter().enumerate() {
        let mut a = Stage::new(&vec![(sym(), PartMode::Poly); part + 1]);
        a.on(part, n);
        let want: Vec<Bits> = (0..16)
            .map(|_| {
                a.block();
                a.bus(part)
            })
            .collect();
        assert!(want.iter().flatten().any(|&x| x != 0), "{n} sounds");
        assert_eq!(buses[part], want, "part {part}, note {n}");
    }
}

#[test]
fn a_handed_over_slot_carries_nothing() {
    let mut s = Stage::new(&[(sym(), PartMode::Poly), (sym(), PartMode::Poly)]);
    s.on(0, 60);
    let a = s.voice_of(0, 60);
    for _ in 0..20 {
        s.block();
    }
    assert_eq!(s.inst.sym().holder(SymSlot::ALL[0]), Some(VoiceIdx::ALL[a]));
    s.off(0, 60);
    s.until_idle(HALO_RINGS);
    assert_eq!(s.inst.sym().free(), SYM_SLOTS);

    s.off(0, 60);
    s.on(1, 67);
    let b = s.voice_of(1, 67);
    assert_ne!(a, b, "B lands on another voice");
    assert_eq!(
        s.inst.sym().holder(SymSlot::ALL[0]),
        Some(VoiceIdx::ALL[b]),
        "B takes A's slot"
    );
    let got: Vec<Bits> = (0..16)
        .map(|_| {
            s.block();
            s.bus(1)
        })
        .collect();
    let mut f = Stage::new(&[(sym(), PartMode::Poly), (sym(), PartMode::Poly)]);
    f.on(1, 67);
    let want: Vec<Bits> = (0..16)
        .map(|_| {
            f.block();
            f.bus(1)
        })
        .collect();
    assert!(want.iter().flatten().any(|&x| x != 0), "B sounds");
    assert_eq!(got, want);
}

#[test]
fn every_lease_comes_home() {
    let most = storm(SampleBudget::for_cpu(u32::MAX));
    assert_eq!(most, SYM_SLOTS, "the storm fills the pool");
    // The chip's ceiling sheds and refuses too.
    storm(SampleBudget::for_cpu(CPU_HZ_REV_V));
}

/// The storm; the most leases out at once.
fn storm(budget: SampleBudget) -> usize {
    const MODES: [ResonatorMode; 4] = [
        ResonatorMode::Modal,
        ResonatorMode::String,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ];
    let mut rng = 0xC0FF_EE11_u32;
    let mut next = |n: u32| {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng % n
    };
    let mut s = Stage::with_budget(&vec![(sym(), PartMode::Poly); 3], budget);
    let mut held: Vec<(usize, u8)> = Vec::new();
    let mut most = 0;
    // Each Part's MODEL, kept while it plays ALGO, which holds none (ADR 0413).
    let mut kept: [ResonatorMode; 3] =
        core::array::from_fn(|part| s.shared.parts[part].params.modal().mode);
    for _ in 0..2_000 {
        if next(4) == 0 {
            let (part, n) = (next(3) as usize, 36 + next(49) as u8);
            s.on(part, n);
            held.push((part, n));
        }
        if next(4) == 0 && !held.is_empty() {
            let (part, n) = held.swap_remove(next(held.len() as u32) as usize);
            s.off(part, n);
        }
        if next(4) == 0 {
            let part = next(3) as usize;
            kept[part] = MODES[next(4) as usize];
            if let Some(modal) = s.shared.parts[part].params.modal_mut() {
                modal.mode = kept[part];
            }
        }
        if next(4) == 0 {
            let part = next(3) as usize;
            let p = &mut s.shared.parts[part].params;
            let engine = match p.engine() {
                EngineType::Algo => EngineType::Modal,
                EngineType::Modal
                | EngineType::Tape
                | EngineType::Va
                | EngineType::Drum
                | EngineType::Prism => EngineType::Algo,
            };
            **p = ParamSnapshot::for_engine(engine);
            if let Some(modal) = p.modal_mut() {
                modal.mode = kept[part];
            }
        }
        s.block();
        most = most.max(s.inst.sym().lent());
    }
    for (part, n) in held {
        s.off(part, n);
    }
    s.until_idle(HALO_RINGS);
    assert_eq!(s.inst.sym().free(), SYM_SLOTS);
    most
}
