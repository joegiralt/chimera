// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The UI and the runner through their triple buffers, as the desktop
/// runs them: the view read, the keys, the publish; then the blocks, each
/// publishing its view.
pub struct ShellRig {
    pub ui: Box<UiState>,
    pub w: Writer<AudioShared>,
    pub r: Reader<AudioShared>,
    view_w: Writer<OrbitView>,
    view_r: Reader<OrbitView>,
    pub inst: Box<Instrument>,
    pub runner: Box<OrbitRunner>,
    /// Each block's events.
    pub sent: Vec<Vec<OrbitEvent>>,
    pub views: Vec<OrbitView>,
    /// A card for `load_new`, and the load's epoch every publish carries.
    card: Card,
    store: MemStore,
    sync: SystemSync,
    set: SystemSettings,
    link: LoadLink,
}

impl ShellRig {
    pub fn new(ui: Box<UiState>) -> ShellRig {
        let buf = Box::leak(Box::new(TripleBuffer::new(
            AudioShared::default(),
            AudioShared::default(),
            AudioShared::default(),
        )));
        let (w, r) = buf.split();
        let (view_w, view_r) = Box::leak(Box::new(orbit_buffer())).split();
        let sr = core::num::NonZeroU32::new(chimera_hal::SAMPLE_RATE).unwrap();
        let mut card = Card::new();
        let mut store = MemStore::new(1);
        let (sync, set, _) = SystemSync::boot(&mut card, &mut store);
        ShellRig {
            ui,
            w,
            r,
            view_w,
            view_r,
            inst: Box::new(Instrument::new(
                chimera_hal::SAMPLE_RATE,
                SampleBudget::for_cpu(CPU_HZ_REV_V),
            )),
            runner: Box::new(OrbitRunner::new(sr)),
            sent: Vec::new(),
            views: Vec::new(),
            card,
            store,
            sync,
            set,
            link: LoadLink::new(),
        }
    }

    pub fn frame(&mut self, input: Input, blocks: usize) {
        self.late(0, input, blocks);
    }

    /// A frame the audio thread interrupts: `first` blocks run between
    /// the UI's view read and its keys, so the keys act on a view already
    /// stale; then the publish and `then` blocks.
    pub fn late(&mut self, first: usize, input: Input, then: usize) {
        self.ui.set_orbit_view(self.view_r.read());
        self.blocks(first);
        feed(&mut self.ui, input);
        let (ui, epoch) = (&self.ui, self.link.epoch());
        self.w.publish(|b| {
            b.update_from(ui.project().perf(), epoch);
            ui.publish_orbit(&mut b.orbit);
        });
        self.blocks(then);
    }

    /// NEW loaded as the shells load a project: `card_work`'s publish,
    /// after the settle, with no block between (the card read). The
    /// blocks of the next frame take it.
    pub fn load_new(&mut self) {
        let ui = &mut *self.ui;
        let go = match ReplaceGuard::check(ui.project(), ui.template(), ProjectSource::New) {
            Ok(go) => go,
            Err(ask) => ask.into_pending().anyway(ui.project()),
        };
        let (w, link) = (&mut self.w, &self.link);
        let loaded = ui.load_project(
            &mut self.card,
            &mut self.store,
            &mut self.sync,
            &mut self.set,
            go,
            link,
            |swap, u| {
                let _ = swap.settle(link, || false);
                w.publish(|b| {
                    b.update_from(u.project().perf(), link.epoch());
                    u.publish_orbit(&mut b.orbit);
                });
            },
        );
        assert!(loaded.is_some(), "NEW loads");
    }

    /// `n` blocks, each publishing its view: with no frame between, the
    /// UI is busy (a card read, a stall).
    pub fn blocks(&mut self, n: usize) {
        for _ in 0..n {
            let ev = self.runner.block(&mut self.inst, self.r.read());
            self.sent.push(ev.iter().collect());
            let v = self.runner.view();
            self.view_w.publish(|o| *o = v);
            self.views.push(v);
        }
    }

    pub fn idle(&mut self, blocks: usize) {
        self.frame(Input::default(), blocks);
    }

    pub fn b6(&mut self) {
        self.frame(Input::press(chimera_hal::ButtonId::B6), 1);
        self.frame(Input::release(chimera_hal::ButtonId::B6), 1);
    }

    pub fn tap(&mut self, b: chimera_hal::ButtonId) {
        self.frame(Input::press(b).at(0), 1);
        self.frame(Input::release(b).at(100), 1);
    }

    pub fn view(&self) -> OrbitView {
        self.runner.view()
    }

    /// Frames of one block until `f` holds of the view.
    pub fn until(&mut self, f: impl Fn(&OrbitView) -> bool) {
        for _ in 0..200_000 {
            if f(&self.view()) {
                return;
            }
            self.idle(1);
        }
        panic!("never");
    }
}
