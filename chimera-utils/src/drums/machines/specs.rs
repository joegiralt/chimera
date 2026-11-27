// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Id, Spec};

/// Knob sets checked against the Machinedrum manual's Appendix A (OS
/// 1.63), our own names; the design note's machine table says what
/// differs.
pub const SPECS: [Spec; 34] = {
    const fn s(
        id: Id,
        name: &'static str,
        family: &'static str,
        kernel: &'static str,
        knobs: [&'static str; 8],
        more: [u8; 2],
    ) -> Spec {
        Spec {
            id,
            name,
            family,
            kernel,
            knobs,
            more,
            ships: !matches!(
                id,
                Id::ToneRim
                    | Id::VoxKick
                    | Id::VoxSnare
                    | Id::VoxHat
                    | Id::VoxClick
                    | Id::VoxRoll
                    | Id::BodyBar
                    | Id::BodyPan
                    | Id::BodyGong
                    | Id::BodyTabla
                    | Id::BodySpring
                    | Id::LpgBongo
                    | Id::FilterPing
            ),
        }
    }
    [
        s(
            Id::ToneKick,
            "TONE KICK",
            "TONE",
            "body",
            [
                "PITCH",
                "DECAY",
                "SWEEP",
                "SWEEP TIME",
                "CLICK",
                "DRIVE",
                "START",
                "HARMONICS",
            ],
            [0, 0],
        ),
        s(
            Id::ToneSnare,
            "TONE SNARE",
            "TONE",
            "body",
            [
                "PITCH",
                "DECAY",
                "BUMP",
                "SNAP",
                "SNAP DECAY",
                "TONE",
                "INTERVAL",
                "DRIVE",
            ],
            [60, 0],
        ),
        s(
            Id::ToneTom,
            "TONE TOM",
            "TONE",
            "body",
            [
                "PITCH",
                "DECAY",
                "SWEEP",
                "SWEEP TIME",
                "NOISE",
                "DAMP",
                "DRIVE",
                "DRIVE TYPE",
            ],
            [0, 0],
        ),
        s(
            Id::ToneClap,
            "TONE CLAP",
            "TONE",
            "burst",
            [
                "TONE",
                "DECAY",
                "CLAPS",
                "SPREAD",
                "TAIL",
                "RING",
                "HARDNESS",
                "ROOM TONE",
            ],
            [64, 127],
        ),
        s(
            Id::ToneRim,
            "TONE RIM",
            "TONE",
            "body",
            ["PITCH", "DECAY", "TONE", "CLICK", "RING", "NOISE", "-", "-"],
            [0, 0],
        ),
        s(
            Id::ToneCowbell,
            "TONE COWBELL",
            "TONE",
            "metal",
            [
                "PITCH", "DECAY", "INTERVAL", "TONE", "RING", "DRIVE", "DAMP", "BUMP",
            ],
            [76, 0],
        ),
        s(
            Id::ToneCymbal,
            "TONE CYMBAL",
            "TONE",
            "metal",
            [
                "PITCH", "DECAY", "TONE", "SPREAD", "RING", "SHIMMER", "TOP", "TOP TUNE",
            ],
            [76, 64],
        ),
        s(
            Id::MetalHat,
            "METAL HAT",
            "TONE",
            "metal",
            [
                "PITCH",
                "DECAY",
                "TONE",
                "SPREAD",
                "RING",
                "NOISE",
                "HIGH PASS",
                "LOW PASS",
            ],
            [64, 127],
        ),
        s(
            Id::FmKick,
            "FM KICK",
            "FM",
            "fm",
            [
                "PITCH",
                "DECAY",
                "SWEEP",
                "MOD",
                "RATIO",
                "MOD DECAY",
                "SWEEP TIME",
                "FEEDBACK",
            ],
            [50, 0],
        ),
        s(
            Id::FmSnare,
            "FM SNARE",
            "FM",
            "fm",
            [
                "PITCH",
                "DECAY",
                "NOISE",
                "NOISE DECAY",
                "MOD",
                "RATIO",
                "MOD DECAY",
                "HIGH PASS",
            ],
            [40, 64],
        ),
        s(
            Id::FmHat,
            "FM HAT",
            "FM",
            "fm",
            [
                "PITCH",
                "DECAY",
                "TREMOLO",
                "TREMOLO RATE",
                "MOD",
                "FEEDBACK",
                "RATIO",
                "MOD DECAY",
            ],
            [64, 64],
        ),
        s(
            Id::BodyKick,
            "BODY KICK",
            "BODY",
            "membrane",
            [
                "PITCH", "DECAY", "HARDNESS", "MALLET", "TENSION", "DAMP", "POSITION", "-",
            ],
            [20, 0],
        ),
        s(
            Id::BodySnare,
            "BODY SNARE",
            "BODY",
            "membrane",
            [
                "PITCH",
                "DECAY",
                "HARDNESS",
                "TENSION",
                "WIRES",
                "WIRE DECAY",
                "RING",
                "DAMP",
            ],
            [30, 0],
        ),
        s(
            Id::BodyTom,
            "BODY TOM",
            "BODY",
            "membrane",
            [
                "PITCH", "DECAY", "HARDNESS", "TENSION", "DAMP", "POSITION", "MALLET", "SIZE",
            ],
            [40, 64],
        ),
        s(
            Id::BodyBell,
            "BODY BELL",
            "BODY",
            "membrane",
            [
                "PITCH",
                "DECAY",
                "HARDNESS",
                "STRUCTURE",
                "BRIGHT",
                "DAMP",
                "TENSION",
                "-",
            ],
            [0, 0],
        ),
        s(
            Id::BodyShaker,
            "BODY SHAKER",
            "BODY",
            "burst",
            [
                "GRAINS",
                "DECAY",
                "GRAIN LENGTH",
                "TONE",
                "SHAKE",
                "RING",
                "HARDNESS",
                "-",
            ],
            [64, 0],
        ),
        s(
            Id::BodyWood,
            "BODY WOOD",
            "BODY",
            "membrane",
            [
                "PITCH", "DECAY", "HARDNESS", "MATERIAL", "RING", "CLICK", "DUAL", "TUNE",
            ],
            [0, 64],
        ),
        s(
            Id::BodyHand,
            "BODY HAND",
            "BODY",
            "membrane",
            [
                "PITCH", "DECAY", "HAND", "SHELL", "STROKE", "TENSION", "BRIGHT", "POSITION",
            ],
            [64, 50],
        ),
        s(
            Id::MetalJingle,
            "METAL JINGLE",
            "TONE",
            "metal",
            [
                "PITCH", "DECAY", "JINGLES", "SHAKE", "TONE", "RING", "HEAD", "SPREAD",
            ],
            [0, 40],
        ),
        s(
            Id::PlainSine,
            "PLAIN SINE",
            "PLAIN",
            "plain",
            ["PITCH", "DECAY", "SWEEP", "SWEEP TIME", "-", "-", "-", "-"],
            [0, 0],
        ),
        s(
            Id::PlainNoise,
            "PLAIN NOISE",
            "PLAIN",
            "plain",
            ["DECAY", "TONE", "-", "-", "-", "-", "-", "-"],
            [0, 0],
        ),
        s(
            Id::PlainImpulse,
            "PLAIN IMPULSE",
            "PLAIN",
            "plain",
            [
                "PITCH",
                "DECAY",
                "SWEEP",
                "SWEEP TIME",
                "-",
                "-",
                "WIDTH",
                "-",
            ],
            [117, 0],
        ),
        s(
            Id::VoxKick,
            "VOX KICK",
            "VOX",
            "vox",
            [
                "PITCH", "DECAY", "PRESSURE", "LIPS", "BURST", "HUM", "TRACT", "DRIVE",
            ],
            [50, 40],
        ),
        s(
            Id::VoxSnare,
            "VOX SNARE",
            "VOX",
            "vox",
            [
                "BURST", "HISS", "DECAY", "TRACT", "PRESSURE", "AIR", "INHALE", "PITCH",
            ],
            [0, 64],
        ),
        s(
            Id::VoxHat,
            "VOX HAT",
            "VOX",
            "vox",
            [
                "BURST", "HISS", "DECAY", "TRACT", "AIR", "EDGE", "PITCH", "PRESSURE",
            ],
            [64, 30],
        ),
        s(
            Id::VoxClick,
            "VOX CLICK",
            "VOX",
            "vox",
            [
                "PITCH", "TONGUE", "RING", "BURST", "AIR", "TRACT", "HOLLOW", "PRESSURE",
            ],
            [10, 30],
        ),
        s(
            Id::VoxRoll,
            "VOX ROLL",
            "VOX",
            "vox",
            [
                "PITCH", "DECAY", "LIPS", "HUM", "AIR", "TRACT", "JITTER", "DRIVE",
            ],
            [50, 30],
        ),
        s(
            Id::BodyBar,
            "BODY BAR",
            "BODY",
            "modes",
            [
                "PITCH", "DECAY", "HARDNESS", "BAR", "TREMOLO", "BUZZ", "RATE", "POSITION",
            ],
            [50, 40],
        ),
        s(
            Id::BodyPan,
            "BODY PAN",
            "BODY",
            "modes",
            [
                "PITCH",
                "DECAY",
                "HARDNESS",
                "SHELL",
                "OVERTONES",
                "HAND",
                "BLOOM",
                "SYMPATHY",
            ],
            [60, 30],
        ),
        s(
            Id::BodyGong,
            "BODY GONG",
            "BODY",
            "modes",
            [
                "PITCH", "DECAY", "HARDNESS", "SHAPE", "GLIDE", "RUB", "SWELL", "BEAT",
            ],
            [40, 40],
        ),
        s(
            Id::BodyTabla,
            "BODY TABLA",
            "BODY",
            "modes",
            [
                "PITCH",
                "DECAY",
                "HAND",
                "DRUM",
                "STROKE",
                "PRESS",
                "SWOOP",
                "SWOOP TIME",
            ],
            [0, 50],
        ),
        s(
            Id::BodySpring,
            "BODY SPRING",
            "BODY",
            "spring",
            [
                "PITCH", "DECAY", "CHIRP", "SHAKE", "TUBE", "DAMP", "TONE", "SPRINGS",
            ],
            [90, 0],
        ),
        s(
            Id::LpgBongo,
            "LPG BONGO",
            "LPG",
            "lpg",
            [
                "PITCH", "DECAY", "COLOR", "STRIKE", "FM", "TONE", "RATIO", "BEND",
            ],
            [40, 30],
        ),
        s(
            Id::FilterPing,
            "FILTER PING",
            "LPG",
            "ping",
            [
                "PITCH",
                "DECAY",
                "SWEEP",
                "DRIVE",
                "NOISE",
                "TYPE",
                "SWEEP TIME",
                "WIDTH",
            ],
            [30, 10],
        ),
    ]
};
