// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A UI with a card in the slot: `MemStore` behind the shell's
/// `card_work`, run after every frame of input.
pub struct Rig<'u> {
    pub ui: &'u mut UiState,
    pub s: MemStore,
    card: Card,
    sync: SystemSync,
    set: SystemSettings,
    link: LoadLink,
}

impl<'u> Rig<'u> {
    pub fn new(ui: &'u mut UiState, mut s: MemStore) -> Self {
        let mut card = Card::new();
        let (sync, set, _) = SystemSync::boot(&mut card, &mut s);
        Rig {
            ui,
            s,
            card,
            sync,
            set,
            link: LoadLink::new(),
        }
    }

    pub fn work(&mut self) {
        let link = &self.link;
        let cx = CardCx {
            card: &mut self.card,
            store: &mut self.s,
            sync: &mut self.sync,
            settings: &mut self.set,
        };
        let _ = self
            .ui
            .card_work(chimera_core::errand::Errand::HOST, cx, link, |swap, _| {
                let _ = swap.settle(link, || false);
            });
    }

    /// The load epoch: what a snapshot published now carries.
    pub fn epoch(&self) -> u32 {
        self.link.epoch()
    }

    pub fn tap(&mut self, b: ButtonId) {
        tap(self.ui, b);
        self.work();
    }

    pub fn hold(&mut self, b: ButtonId) {
        hold(self.ui, b);
        self.work();
    }

    pub fn feed(&mut self, i: Input) {
        feed(self.ui, i);
        self.work();
    }

    /// Out of SETTINGS, MENU, then down the tree by row label.
    pub fn to(&mut self, labels: &[&str]) {
        use chimera_core::ui::settings::rows;
        while self.ui.in_settings() {
            self.tap(ButtonId::Menu);
        }
        self.tap(ButtonId::Menu);
        let mut path = Vec::new();
        for l in labels {
            let i = rows(&path).iter().position(|r| r.label == *l).unwrap();
            for _ in 0..i {
                self.feed(Input::press(ButtonId::Plus));
            }
            self.feed(Input::press(ButtonId::Edit));
            path.push(i as u8);
        }
    }

    /// The bar to row `i`.
    pub fn bar_to(&mut self, i: usize) {
        let row = |r: &Rig| r.ui.location().settings().unwrap().row() as usize;
        // A lap of the longest list at most: a page with no row `i` (none
        // at all, private #902) fails here rather than spinning.
        let mut lap = 0..=u8::MAX as usize;
        while row(self) != i {
            assert!(
                lap.next().is_some(),
                "bar_to({i}): stuck at row {} after a lap",
                row(self)
            );
            let k = if row(self) < i {
                ButtonId::Plus
            } else {
                ButtonId::Minus
            };
            self.feed(Input::press(k));
        }
    }

    /// `f` loaded through LOAD, then out of SETTINGS.
    pub fn load(&mut self, f: ProjectFile) {
        self.to(&["PROJECT", "LOAD PROJECT"]);
        let l = self.ui.listing();
        let i = (0..l.len())
            .find(|&i| l.entry(i).unwrap().file() == f)
            .expect("listed");
        self.bar_to(i);
        self.tap(ButtonId::Edit);
        assert_eq!(self.ui.project().meta().file(), Some(f));
        while self.ui.in_settings() {
            self.tap(ButtonId::Menu);
        }
        self.ui.update(UiTick::for_test());
    }
}

/// The id above the highest on the card, demo range included: these tests
/// keep small ids on screen, which a real save's floor (10) would not.
pub fn next_low(_: &mut Card, s: &mut MemStore) -> ProjectFile {
    use chimera_hal::store::{Dir, Store};
    let vol = s.mount().unwrap();
    let mut top = 0;
    let _ = s.list(vol, Dir::Projects, &mut |f, _| {
        let n = f.stem()[1..]
            .iter()
            .fold(0, |n, d| n * 10 + u32::from(d - b'0'));
        top = top.max(n);
    });
    ProjectFile::for_test(chimera_core::storage::ProjectId::new(top + 1).unwrap(), vol)
}

/// A project named `n` saved to the card at its next id.
pub fn put(s: &mut MemStore, n: &str) -> ProjectFile {
    put_with(s, n, |_| {})
}

/// `put`, with `edit` run on the new project first.
pub fn put_with(s: &mut MemStore, n: &str, edit: impl FnOnce(&mut Project)) -> ProjectFile {
    let mut card = Card::new();
    let (mut p, _) = Project::boxed();
    edit(&mut p);
    p.set_name(ProjectName::new(n).unwrap());
    let f = next_low(&mut card, s);
    let fresh = chimera_core::project::FreshFile::for_test(f);
    assert!(matches!(
        save_project(&mut card, s, &mut p, SaveTo::Fresh(fresh)).out,
        ProjectNote::Saved(_)
    ));
    f
}

/// A card with three projects.
pub fn three() -> (MemStore, [ProjectFile; 3]) {
    let mut s = MemStore::new(1);
    let f = ["ALPHA", "BETA", "GAMMA"].map(|n| put(&mut s, n));
    (s, f)
}

/// An edit that leaves the project Modified, its name kept.
pub fn modify(ui: &mut UiState) {
    let p = chimera_core::project::PartId::ALL[0];
    ui.project_mut().edit_part(p).sound.params.filter.cutoff *= 0.5;
    ui.update(UiTick::for_test());
    assert_eq!(
        ui.project_status(),
        chimera_core::project::ProjectStatus::Modified
    );
}

/// ALPHA loaded and edited, then LOAD on BETA: LOAD BETA?
pub fn prompt_load(ui: &mut UiState) {
    let (s, [a, b, _]) = three();
    let mut r = Rig::new(ui, s);
    r.load(a);
    modify(r.ui);
    r.to(&["PROJECT", "LOAD PROJECT"]);
    let l = r.ui.listing();
    let i = (0..l.len()).find(|&i| l.entry(i).unwrap().file() == b);
    r.bar_to(i.unwrap());
    r.tap(ButtonId::Edit);
    assert!(r.ui.prompt_open());
}

/// SETTINGS › PROJECT › SAVE PROJECT AS on a fresh project: NAMING.
pub fn naming_save_as(ui: &mut UiState) {
    let mut r = Rig::new(ui, MemStore::new(1));
    r.to(&["PROJECT"]);
    r.bar_to(1);
    r.tap(ButtonId::Edit);
    assert!(r.ui.naming().is_some());
}

/// The shared FX page `node` of the mixer chain, through real presses:
/// MIX+B6 (Part 6's SENDS), then PLUS past it into Part 6's FX.
pub fn to_fx(ui: &mut UiState, node: usize) {
    use chimera_core::ui::nav::{Location, MixPage};
    assert!(node > reg::MIXER_HOME, "{node} is not an FX node");
    feed(ui, Input::chord(ButtonId::Mix, ButtonId::B6));
    // The mixer reopens on the FX page last left: MINUS back to SENDS.
    let sends = Location::mixer(chimera_core::project::PartId::ALL[5], MixPage::Sends);
    for _ in 0..reg::MIXER_CHANNEL_CHAIN.len() {
        if ui.location() == sends {
            break;
        }
        feed(ui, Input::press(ButtonId::Minus));
    }
    assert_eq!(ui.location(), sends);
    plus(ui, node - reg::MIXER_HOME);
    let def = reg::MIXER_CHANNEL_CHAIN.blocks[node].def;
    assert_eq!(
        ui.page(),
        chimera_core::ui::page::PageKey::Part {
            def: def.id,
            op: chimera_core::addr::Op::A
        },
        "{}",
        def.name
    );
}

/// SETTINGS › SYSTEM › DIAGNOSTICS › DEMO's row `node` (debug builds: a
/// release build has no DEMO row).
pub fn to_demo(ui: &mut UiState, node: usize) {
    let row = reg::DEMO_BLOCKS[node].def.short;
    to_leaf(ui, &["SYSTEM", "DIAGNOSTICS", "DEMO", row]);
}
