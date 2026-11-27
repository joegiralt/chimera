// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRead, BlockRef, BlockView, BlockViewMut, Blocks};
use crate::block::Block;
use crate::project::{PartEdit, PartId, Project, part_block_mut};

use super::midi_settings::MidiSettings;
use super::theme_settings::ThemeSettings;
use crate::randomize::Randomize;

/// A Part's blocks plus SETTINGS › THEME and MIDI CONFIG, so those edit
/// through the same slot bindings as any other. Only a block written takes
/// `edit_part`, so only a write moves the project's revision.
pub(super) struct UiBlocks<'a> {
    pub(super) project: &'a mut Project,
    pub(super) part: PartId,
    pub(super) theme: &'a mut ThemeSettings,
    pub(super) midi: &'a mut MidiSettings,
    pub(super) random: &'a mut Randomize,
}

/// `UiBlocks`' shared twin: no `block_mut`, so a frame can't write.
pub(super) struct UiRead<'a> {
    pub(super) project: &'a Project,
    pub(super) part: PartId,
    pub(super) theme: &'a ThemeSettings,
    pub(super) midi: &'a MidiSettings,
    pub(super) random: &'a Randomize,
}

/// Part `part`'s selected pad's sound.
fn pad_sound(project: &Project, part: PartId) -> &crate::dsp::drum::sound::PadSound {
    project.kit(part).pad(project.selected_pad(part)).sound()
}

/// Part `part`'s block `b`, the theme, MIDI CONFIG, or ORBIT's: what both
/// views read.
fn read_block<'a>(
    project: &'a Project,
    part: PartId,
    (theme, midi, random): (&'a ThemeSettings, &'a MidiSettings, &'a Randomize),
    b: BlockRef,
) -> Option<BlockView<'a>> {
    let song = project.orbit();
    let plain = |b: &'a dyn Block| Some(BlockView::Plain(b));
    match b {
        BlockRef::Theme => plain(theme),
        BlockRef::Midi => plain(midi),
        // Closed, no block: a turn reaches nothing (ADR 0232).
        BlockRef::Random => crate::bank2::ui_door(|_| ()).and_then(|_| plain(random)),
        BlockRef::PartMix(p) => plain(project.read_part(p).mix),
        BlockRef::OrbitChords => plain(&song.live().chords),
        BlockRef::OrbitRing(r) => plain(&song.live().rings[r.get() as usize]),
        BlockRef::Tempo => plain(&song.bpm),
        BlockRef::Pad => plain(project.kit(part).pad(project.selected_pad(part))),
        BlockRef::Kit => plain(project.kit(part)),
        BlockRef::PadFilter => plain(pad_sound(project, part).filter()),
        BlockRef::PadAmp => plain(pad_sound(project, part).amp()),
        BlockRef::PadEnv => plain(pad_sound(project, part).env()),
        BlockRef::PadLfo => plain(pad_sound(project, part).lfo()),
        BlockRef::PadRoute(r) => plain(pad_sound(project, part).routes().route(r)),
        _ => project.read_part(part).block(b),
    }
}

impl BlockRead for UiBlocks<'_> {
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>> {
        read_block(
            self.project,
            self.part,
            (self.theme, self.midi, self.random),
            b,
        )
    }
}

impl Blocks for UiBlocks<'_> {
    fn block_mut(&mut self, b: BlockRef) -> Option<BlockViewMut<'_>> {
        match b {
            BlockRef::Theme => Some(BlockViewMut::Plain(self.theme)),
            BlockRef::Midi => Some(BlockViewMut::Plain(self.midi)),
            BlockRef::Random => {
                crate::bank2::ui_door(|_| ()).map(|_| BlockViewMut::Plain(self.random))
            }
            BlockRef::PartMix(p) => Some(BlockViewMut::Plain(self.project.edit_part(p).mix)),
            // A scene's params change through `OrbitSong::edit`, which
            // writes its slot too (ADR 0083): never from here. A caller
            // naming one is a bug the tests catch; release reads nothing.
            BlockRef::OrbitChords | BlockRef::OrbitRing(_) => {
                debug_assert!(false, "{b:?} edits through OrbitSong::edit");
                None
            }
            BlockRef::Tempo => Some(BlockViewMut::Plain(&mut self.project.orbit_mut().bpm)),
            BlockRef::Pad => {
                let pad = self.project.selected_pad(self.part);
                Some(BlockViewMut::Plain(
                    self.project.kit_mut(self.part).pad_mut(pad),
                ))
            }
            BlockRef::Kit => Some(BlockViewMut::Plain(self.project.kit_mut(self.part))),
            // The pad's sound: `KitWriter::publish` takes the edit to the
            // audio, whose next hit plays it.
            BlockRef::PadFilter
            | BlockRef::PadAmp
            | BlockRef::PadEnv
            | BlockRef::PadLfo
            | BlockRef::PadRoute(_) => {
                let pad = self.project.selected_pad(self.part);
                let s = self.project.kit_mut(self.part).pad_mut(pad).sound_mut();
                Some(BlockViewMut::Plain(match b {
                    BlockRef::PadFilter => s.filter_mut(),
                    BlockRef::PadAmp => s.amp_mut(),
                    BlockRef::PadEnv => s.env_mut(),
                    BlockRef::PadLfo => s.lfo_mut(),
                    BlockRef::PadRoute(r) => s.routes_mut().route_mut(r),
                    _ => return None,
                }))
            }
            _ => {
                let PartEdit { sound, mix, fx } = self.project.edit_part(self.part);
                part_block_mut(sound, mix, fx, b)
            }
        }
    }
}

impl BlockRead for UiRead<'_> {
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>> {
        read_block(
            self.project,
            self.part,
            (self.theme, self.midi, self.random),
            b,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr::ParamAddr;
    use crate::part::PartParams;

    #[test]
    fn part_mix_edits_the_named_part() {
        let (mut project, _) = Project::boxed();
        let mut theme = ThemeSettings::default();
        let mut midi = MidiSettings::default();
        let [p1, _, p3, ..] = PartId::ALL;
        let a = ParamAddr::new(BlockRef::PartMix(p3), PartParams::CHANNEL);
        let ch = |p: &Project, id| p.part(id).mix.get(PartParams::CHANNEL);
        let before = ch(&project, p1);
        let mut ui = UiBlocks {
            project: &mut project,
            part: p1,
            theme: &mut theme,
            midi: &mut midi,
            random: &mut Randomize::default(),
        };
        ui.block_mut(a.block).unwrap().set(a.param, 9.0);
        assert_eq!(ch(&project, p3), 9.0);
        assert_eq!(ch(&project, p1), before);
        let read = UiRead {
            project: &project,
            part: p1,
            theme: &theme,
            midi: &midi,
            random: &Randomize::DEFAULT,
        };
        assert_eq!(read.block(a.block).unwrap().get(a.param), 9.0);
    }
}
