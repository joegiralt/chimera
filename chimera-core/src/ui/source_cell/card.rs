// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The SOURCE cell's card work and its turns (ADR 0175): bank 2's with
//! `bank2` (`bank2.x`'s `source_cell4card` glob), reached through the UI's
//! table (`bank2::UiDoor`); `SourceCell`'s wrappers are bank 1's.

use super::*;
use crate::ui::notes::silent::{self, Offered};

/// The rows SOURCE stops on, in order: `rows` less the divider.
#[inline(never)]
fn stops(pool: &Pool, card: &[(Stem, u32)]) -> ([SourceRow; MAX_SOURCES + MAX_TAPES], usize) {
    let mut out = [SourceRow::Divider; MAX_SOURCES + MAX_TAPES];
    let mut n = 0;
    for r in rows(pool, card).filter(|r| *r != SourceRow::Divider) {
        out[n] = r;
        n += 1;
    }
    (out, n)
}

/// `heads`, folded to a word (FNV-1a).
#[cfg(feature = "tape")]
fn heads_key(heads: &Heads) -> HeadsKey {
    let words = heads.as_slice().iter().flat_map(|h| [h.first(), h.end()]);
    let k = words.fold(0x811C_9DC5, |k, w| (k ^ w).wrapping_mul(0x0100_0193));
    HeadsKey(NonZeroU32::MIN | k)
}

/// The first streamed source a Part's START, loop or XFADE moved off its
/// heads that `ready` lets re-stage, and the heads it wants. A source two
/// Parts play takes its first Part's heads (private #599); SOURCE names that Part
/// on the other's band (`view::heads_of`).
#[cfg(feature = "tape")]
fn moved_heads(p: &Project, ready: impl Fn(SourceId, &Heads) -> bool) -> Option<(SourceId, Heads)> {
    let pool = p.pool();
    let mut seen = crate::project::SourceSet::EMPTY;
    PartId::ALL.into_iter().find_map(|part| {
        let sound = &p.part(part).sound;
        let r = sound
            .source_ref()
            .filter(|_| sound.engine() == crate::params::EngineType::Tape)?;
        let id = pool.find_source(r)?;
        let first = !seen.contains(id);
        seen = seen.with(id);
        let staged = head_table(pool.held(r)?)?;
        let want = heads_for(r, sound.params.tape()).ok()?;
        let moved =
            first && !staged.is_empty() && !staged.iter().eq(want.as_slice().iter().copied());
        (moved && ready(id, &want)).then_some((id, want))
    })
}

/// Whether SOURCE may stay on the row it stands on, or is passing over it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Here,
    Passing,
}

impl SourceCell {
    fn size(&self, stem: Stem) -> Option<u32> {
        let files = self.card.as_ref()?.tapes.files();
        files.iter().find(|f| f.0 == stem).map(|f| f.1)
    }

    /// SOURCE turned `delta` detents on `part`, over the rows its machine
    /// can play (ADR 0350): a pool row plays at once; a card row is only
    /// shown, dimmed, until MIX + PLUS loads it. While a head is read the
    /// detents add up, so no row is stepped over unread.
    pub(crate) fn turn_in(&mut self, p: &mut Project, part: PartId, delta: i8) {
        let Some(card) = &mut self.card else {
            let owed = match self.job {
                Some(SourceJob::List(on, owed)) if on == part => owed,
                _ => 0,
            };
            self.job = Some(SourceJob::List(part, owed.saturating_add(delta)));
            return;
        };
        let delta = i16::from(delta);
        let chase = match (card.chase, self.at) {
            (Some(chase), Some((on, ..))) if on == part => Some(chase),
            _ => None,
        };
        let reading = matches!(
            self.job,
            Some(SourceJob::Head {
                to: HeadFor::Name,
                ..
            })
        );
        let (detents, last, now) = match (chase, self.at) {
            (Some(chase), _) if reading => {
                let detents = chase.detents.saturating_add(delta);
                // On, or not so far on: the row is read first.
                if (detents > 0) == (chase.detents > 0) && detents != 0 {
                    card.chase = Some(Chase { detents, ..chase });
                    return;
                }
                // Back past where the turn began to wait: from there.
                (self.job, self.at) = (None, None);
                if let Some(Landing::Card(stem)) = chase.last {
                    self.card_row(part, stem, None);
                }
                (detents, chase.last, Stands::Passing)
            }
            // Its head wouldn't read: on from it, never back to it.
            (Some(chase), _) => (delta, chase.last, Stands::Passing),
            (None, Some((on, stem, _))) if on == part => {
                (delta, Some(Landing::Card(stem)), Stands::Here)
            }
            (None, _) => (delta, None, Stands::Here),
        };
        self.walk(p, part, detents, last, now);
    }

    /// `detents` on (below 0: back), a row that plays each: to the last of
    /// them, or to a file whose head must be read to know (its shape counts
    /// on this machine), the rest after it. Past the end, on the last met;
    /// none met, SOURCE stays if it may, else it is back on `last`, or with
    /// none off the card, on what the Part plays. One call site a caller:
    /// the machine outliner shares a repeated call from bank 1.
    #[inline(never)]
    fn walk(
        &mut self,
        p: &mut Project,
        part: PartId,
        mut detents: i16,
        mut last: Option<Landing>,
        now: Stands,
    ) {
        let Some(card) = &mut self.card else { return };
        card.chase = None;
        let (mut steps, n) = stops(p.pool(), card.tapes.files());
        let steps = steps.get_mut(..n).unwrap_or_default();
        let at = match self.at {
            Some((on, stem, _)) if on == part => Some(stem),
            _ => None,
        };
        let Offered { kept, stands } = silent::offered(steps, p, part, at, &self.heads, card);
        let picky = p.part(part).sound.params.tape().takes().picky();
        let on = detents > 0;
        let mut next = match (on, stands) {
            (true, None) => Some(0),
            (true, Some(here)) => here.checked_add(1),
            (false, None) => kept.checked_sub(1),
            (false, Some(here)) => here.checked_sub(1),
        };
        // Back on a pool row it met: the Part doesn't play it yet.
        if let (Stands::Passing, None, Some(Landing::Pool(id))) = (now, at, last) {
            let mut here = 0;
            while here < kept {
                if matches!(steps.get(here), Some(SourceRow::Pool(row)) if *row == id) {
                    next = match on {
                        true => here.checked_add(1),
                        false => here.checked_sub(1),
                    };
                }
                here += 1;
            }
        }
        let mut to = None;
        while detents != 0
            && let Some(here) = next
            && here < kept
            && let Some(&row) = steps.get(here)
        {
            match row {
                SourceRow::Pool(id) => last = Some(Landing::Pool(id)),
                SourceRow::Card { stem, .. } if picky && self.heads.get(stem).is_none() => {
                    card.chase = Some(Chase { detents, last });
                    return self.card_row(part, stem, Some(HeadFor::Name));
                }
                SourceRow::Card { stem, .. } => last = Some(Landing::Card(stem)),
                SourceRow::Divider => {}
            }
            to = last;
            detents -= detents.signum();
            next = match on {
                true => here.checked_add(1),
                false => here.checked_sub(1),
            };
        }
        if to.is_none() && now == Stands::Passing {
            self.at = None;
            to = last;
        }
        self.land(p, part, to);
    }

    /// SOURCE on row `to`, its name read if it isn't known.
    #[inline(always)]
    fn land(&mut self, p: &mut Project, part: PartId, to: Option<Landing>) {
        match to {
            Some(Landing::Pool(id)) => {
                self.at = None;
                if let Some(r) = held(p.pool(), id) {
                    self.pick(p, part, r);
                }
            }
            Some(Landing::Card(stem)) => {
                let unread = self.heads.get(stem).is_none();
                self.card_row(part, stem, if unread { Some(HeadFor::Label) } else { None });
            }
            None => {}
        }
    }

    /// SOURCE on card row `stem`, its head read for `to`.
    #[inline(always)]
    fn card_row(&mut self, part: PartId, stem: Stem, to: Option<HeadFor>) {
        let size = self.size(stem).unwrap_or_default();
        self.at = Some((part, stem, size));
        if let Some(to) = to {
            self.job = Some(SourceJob::Head {
                part,
                stem,
                size,
                to,
            });
        }
    }

    /// SOURCE is on card row `stem` of `part`.
    #[inline(always)]
    fn stands(&self, part: PartId, stem: Stem) -> bool {
        matches!(self.at, Some((on, at, _)) if on == part && at == stem)
    }

    /// `part`'s machine plays card file `head` of `size` B.
    #[inline(always)]
    fn offers(&self, project: &Project, part: PartId, head: &SourceHead, size: u32) -> bool {
        let tape = project.part(part).sound.params.tape();
        let cost = card_cost(size).unwrap_or_default();
        silent::offers_card(tape, cost, Some(head))
    }

    /// Card row `head` read as SOURCE came onto it, in a chase: one of its
    /// detents if `part`'s machine `plays` it. Then on.
    #[inline(always)]
    fn named_in(&mut self, p: &mut Project, part: PartId, head: &SourceHead, plays: bool) {
        let Some(card) = &mut self.card else { return };
        let Some(Chase { detents, last }) = card.chase else {
            return;
        };
        let stem = head.sref.stem();
        let takes = p.part(part).sound.params.tape().takes();
        let (detents, last, now) = match plays {
            true => (
                detents - detents.signum(),
                Some(Landing::Card(stem)),
                Stands::Here,
            ),
            false => {
                if !takes.plays(head.shape) {
                    card.refuse(stem, takes);
                }
                (detents, last, Stands::Passing)
            }
        };
        self.walk(p, part, detents, last, now);
    }

    /// `part` plays pool source `r`: the memory turned, the head's ROOT
    /// and PERIOD copied, read first if it isn't cached.
    fn pick(&mut self, p: &mut Project, part: PartId, r: SourceRef) {
        if p.part(part).sound.source_ref() == Some(r) {
            return;
        }
        let head = self.heads.get(r.stem());
        self.memo.turn(p.edit_part(part).sound, r, head.as_ref());
        if let (None, Some(size)) = (head, self.size(r.stem())) {
            self.job = Some(SourceJob::Head {
                part,
                stem: r.stem(),
                size,
                to: HeadFor::Pick,
            });
        }
    }

    /// MIX + PLUS on SOURCE: loads the card row it's on, if it fits:
    /// whole, or too big for the arena as its heads (spec § 5.6), or says
    /// why the Part needs it whole.
    pub(crate) fn load_in(&mut self, p: &mut Project, part: PartId) {
        let Some((_, stem, size)) = self.at.filter(|a| a.0 == part) else {
            return;
        };
        match self.kind_in(p, part, stem) {
            #[cfg(feature = "tape")]
            Some((head, LoadKind::Streamed(heads))) => {
                if let Some(l) = StreamLoad::start(p, head, heads) {
                    self.job = Some(SourceJob::Stream(part, l));
                }
            }
            Some((_, LoadKind::Refused(why))) => self.note = Some(SourceNote::Refused(why)),
            _ => {
                if let Some(l) = SourceLoad::start(p, stem, size) {
                    self.job = Some(SourceJob::Load(part, l));
                }
            }
        }
    }

    /// How card row `stem` loads for `part`, its head once read, with the
    /// START and END the pick will give it (`SourceMemo::turn`). Whole
    /// only without TAPE.
    pub(crate) fn kind_in(
        &self,
        p: &Project,
        part: PartId,
        stem: Stem,
    ) -> Option<(SourceHead, LoadKind)> {
        if !cfg!(feature = "tape") {
            return None;
        }
        let head = self.heads.get(stem)?;
        let sound = &p.part(part).sound;
        let mut t: TapeEngineParams = *sound.params.tape();
        if sound.source_ref() != Some(head.sref) {
            (t.start, t.end) = self.memo.get(stem).map_or((0.0, 1.0), |m| (m.start, m.end));
        }
        Some((head, load_kind(&head, p.pool().free(), &t)))
    }

    #[cfg(feature = "tape")]
    pub(crate) fn rehead_in(&mut self, p: &mut Project) {
        if self.job.is_some() {
            return;
        }
        // Neither a source that can't re-stage yet (a note holds it, and
        // nothing is free beside it: private #598) nor one stuck on these heads
        // keeps the others waiting.
        let pool = p.pool();
        let ready = |id: SourceId, h: &Heads| {
            pool.can_rehead(id) && self.stuck[id.index()] != Some(heads_key(h))
        };
        let Some((id, heads)) = moved_heads(p, ready) else {
            self.wait = None;
            return;
        };
        let w = match self.wait {
            Some(w) if w.id == id && w.heads == heads => w,
            _ => Wait {
                id,
                heads,
                frames: UiFrames(0),
            },
        };
        let frames = w.frames.next();
        self.wait = Some(Wait { frames, ..w });
        if frames.at_least(REHEAD) {
            self.job = StreamLoad::rehead(p, id, heads).map(SourceJob::Rehead);
        }
    }

    /// The card's sources listed. A row whose file is gone is left for
    /// what the Part plays, never a neighbour MIX + PLUS would load; a turn
    /// reading its way over the rows goes on over these. One that fails
    /// leaves no list, so the next turn lists again.
    #[inline(never)]
    fn list(&mut self, store: &mut dyn Store, ready: &Ready) -> Result<(), StoreError> {
        let chase = self.card.take().and_then(|listed| listed.chase);
        self.card = Some(Listed::new(&TapeList::list(store, ready)?));
        if let Some((_, stem, _)) = self.at
            && self.size(stem).is_none()
        {
            self.at = None;
            // Its name is of no use now, and reading it would fail.
            if let Some(SourceJob::Head {
                to: HeadFor::Name | HeadFor::Label,
                ..
            }) = self.job
            {
                self.job = None;
            }
        } else if let Some(mut chase) = chase {
            if let Some(Landing::Card(stem)) = chase.last
                && self.size(stem).is_none()
            {
                chase.last = None;
            }
            if let Some(listed) = &mut self.card {
                listed.chase = Some(chase);
            }
        }
        Ok(())
    }

    /// SOURCE turned with the card unlisted, for `why`: over the pool's
    /// rows alone, off a card row only back. `why` is said when the turn
    /// moves nothing. No list is kept, so the next turn asks the card again.
    #[inline(never)]
    fn turn_pool(&mut self, project: &mut Project, part: PartId, delta: i8, why: SourceNote) {
        let on_card = matches!(self.at, Some((on, ..)) if on == part);
        let was = (on_card, project.part(part).sound.source_ref());
        if delta < 0 || !on_card {
            // By value: a borrowed `EMPTY` is 516 B of bank 1's rodata.
            let none = TapeList::EMPTY;
            self.card = Some(Listed::new(&none));
            self.turn_in(project, part, delta);
            self.card = None;
        }
        let on_card = matches!(self.at, Some((on, ..)) if on == part);
        let now = (on_card, project.part(part).sound.source_ref());
        self.note = (now == was).then_some(why);
    }

    /// Every card pass, before the cell's own work: the card listed again
    /// if the console changed its sources since (`source_changes`), in the
    /// loop that answered it and never under BUSY, which would refuse the
    /// host's next `ls`. A card that won't list says nothing until the next
    /// turn. That turn with no card to mount is made here, over the pool.
    #[inline(never)]
    pub(crate) fn relist(&mut self, card: &mut Card, store: &mut dyn Store, project: &mut Project) {
        if let Some(SourceJob::List(part, delta)) = self.job {
            if card.run(store, |_, _| Ok::<_, StoreError>(())).is_err() {
                self.job = None;
                self.turn_pool(project, part, delta, SourceNote::ReadFailed);
            }
        } else if self
            .card
            .as_ref()
            .is_some_and(|listed| listed.changes != source_changes())
            && card
                .run(store, |store, ready| self.list(store, ready))
                .is_err()
        {
            self.card = None;
        }
    }

    pub(crate) fn run_in(&mut self, job: SourceJob, s: &mut dyn Store, r: &Ready, p: &mut Project) {
        match job {
            SourceJob::List(part, delta) => match self.list(s, r) {
                Ok(()) => {
                    self.note = None;
                    self.turn_in(p, part, delta);
                }
                Err(why) => self.turn_pool(p, part, delta, said(why)),
            },
            SourceJob::Head {
                part,
                stem,
                size,
                to,
            } => match read_head(s, r, stem, size) {
                Ok(h) => {
                    // A chase's that doesn't play there isn't kept. One call:
                    // two would put `put` in bank 1.
                    let chased = to == HeadFor::Name && self.stands(part, stem);
                    let plays = !chased || self.offers(p, part, &h, size);
                    if plays {
                        self.heads.put(h);
                    }
                    let sound = &p.part(part).sound;
                    match to {
                        HeadFor::Pick if sound.source_ref() == Some(h.sref) => {
                            p.edit_part(part).sound.pick_source(&h, None);
                        }
                        // The library's Sound still on it: loaded as on
                        // its card row (private #600).
                        // The cell's own row on another Part is kept.
                        HeadFor::Load
                            if sound.source_ref() == Some(h.sref)
                                && self.at.is_none_or(|a| a.0 == part) =>
                        {
                            self.at = Some((part, stem, size));
                            self.load_in(p, part);
                        }
                        // Read, it can't play there: on to the next that may.
                        HeadFor::Name if chased => self.named_in(p, part, &h, plays),
                        HeadFor::Pick | HeadFor::Load | HeadFor::Name | HeadFor::Label => {}
                    }
                }
                Err(w) => self.note = Some(w),
            },
            SourceJob::Load(part, mut l) => match l.step(s, r, p) {
                LoadStep::More => self.job = Some(SourceJob::Load(part, l)),
                // Its head was read when the cell came onto its row.
                LoadStep::Done(_, h) => {
                    self.at = None;
                    self.pick(p, part, h.sref);
                }
                LoadStep::Failed(w) => self.note = Some(w),
            },
            #[cfg(feature = "tape")]
            SourceJob::Stream(part, mut l) => match l.step(s, r, p, STEP_BYTES as usize) {
                StreamStep::More => self.job = Some(SourceJob::Stream(part, l)),
                StreamStep::Done(_) => {
                    self.at = None;
                    self.pick(p, part, l.sref());
                }
                StreamStep::Failed(f) => self.note = Some(stream_note(f)),
            },
            #[cfg(feature = "tape")]
            SourceJob::Rehead(mut l) => match l.step(s, r, p, STEP_BYTES as usize) {
                StreamStep::More => self.job = Some(SourceJob::Rehead(l)),
                StreamStep::Done(_) => {}
                // A card fault, or a note that started during the head
                // read with nothing free beside it (private #761 m8): passing, so
                // tried again after another `REHEAD` once `can_rehead`
                // lets it.
                StreamStep::Failed(StreamFail::Sounding) => self.wait = None,
                StreamStep::Failed(StreamFail::Read(e))
                    if crate::storage::CardFault::store_error(&e).is_some() =>
                {
                    self.wait = None
                }
                // Not again until the heads it wants change, or the card.
                StreamStep::Failed(_) => {
                    if let Some(w) = self.wait {
                        self.stuck[w.id.index()] = Some(heads_key(&w.heads));
                    }
                }
            },
            // `UiState::lib_step`'s, not this.
            SourceJob::Stage(l) => self.job = Some(SourceJob::Stage(l)),
        }
    }
}
