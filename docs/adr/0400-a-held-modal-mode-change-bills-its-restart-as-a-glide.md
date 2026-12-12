<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0400. A held MODAL MODE change bills its restart as a glide

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (asked for the restart to be billed), firmware
- **Applies to:** `ModalEngine::RESTART` (`chimera-engine/src/dsp/modal/mod.rs`), `Voice::modal_restart_extra` (`dsp/voice/cost.rs`), `AdmitDoor::passing` (`instrument/admission.rs`, `instrument/sym_admit.rs`)
- **Would supersede in part:** [0262](0262-voices-bill-their-worst-marginal-block-the-fixed-overhead-uses-the-ui-share.md) decision 4, for the SWITCH row only

## Context
A MODE change under a held MODAL note fades the old model, rebuilds the slot into the new one and strikes the note again. The voice is billed the costlier of the two models' steady costs (`held_model_extra`, private #183), never the restart. ADR 0262 decision 4 left the SWITCH row (STRING and SYMP flipped every 4 blocks) to ADR 0061's UI headroom. On the 0.3 unit (2026-10-26) SWITCH read 880 against 637 billed with the Part's routes in, 811 against 503 with them off (private #835, from #834's run for ADR 0218). It has not been read on 0.4.

## Decision
1. `ModalEngine::RESTART` MUST be 310 cycles a sample: the larger gap, 308, rounded up.
2. A voice MUST bill `RESTART` while it is active, held, and its slot plays another MODAL model than its Part's stored MODE (`Voice::modal_restart_extra`). A released note fades without a restart and bills none; other engines' switches are unchanged.
3. It MUST bill as a glide (`VoiceSlot::glide`, ADR 0117): admission judges new notes with it, the shed loop never counts it. A MODE flip never sheds the notes it restarts.
4. It MUST be computed in bank 2: the admission door's `passing` entry (was `follows`), beside the DRUM hit's live follow. With the door closed it bills nothing.
5. Like every bill, it is taken once a publish (`Instrument::recost`): from the publish that switches MODE until the next one.

## Check
`chimera-core/tests/modal_resonator_test/restart.rs`: a held STRING note switched to each other MODE bills `RESTART`; a released note, or an edit that keeps MODE, bills none. `just check-door-placed` keeps `Instrument>::passing_in` in bank 2.

## Alternatives considered
- **Leave it in the UI headroom** (ADR 0262 decision 4): the owner asked for it billed.
- **A shed-counted reserve, as the reverb's `RevBill`:** it would shed a voice to make room for the note being restarted.
- **The routes-in gap, 243:** under the routes-off reading.
- **A recost when the restart lands:** bank-1 code in the voice's fade path.

## Consequences
- Bank 1: 0 B on `orbit` and `default` (`just check-bank1`, 2026-12-11; the door call gains `shared`). Bank 2: one compare and an add per sounding voice a publish.
- Voices: none lost on a steady Sound; during the window after a MODE flip a new note may be refused when the pool is within 310 a held MODAL voice of full.
- The bill stays until the next publish, even once the restart has landed: conservative, as glides are.
- Owed: SWITCH re-read on the 0.4 unit, and `RESTART` set from it (https://github.com/joegiralt/chimera/issues/97).
- Knob-move rows SEM SWEEP and VA WAVE stay under ADR 0262 decision 4.

## Sources
ADR 0061, 0117, 0218, 0262, 0343; private #183, private #834, private #835.
