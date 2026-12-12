// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::ui::draw;
use crate::ui::glyph::{
    Accidental, Braid, BraidPart, Cube, CubePart, Rings, RingsPart, TAIL_COLS, Tail,
};
use crate::ui::theme;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

/// The flat's bowl beside its stem, `(dx, dy, w)` spans from the
/// stem's right and the note's centre: round at the top, tapering in.
const FLAT_BOWL: [(i32, i32, i32); 6] = [
    (0, -3, 3),
    (2, -2, 2),
    (2, -1, 2),
    (1, 0, 2),
    (0, 1, 2),
    (0, 2, 1),
];

/// The STAFF glyph at the band's right: three MID lines and an accent
/// notehead `step` diatonic steps above the middle one, MID ledger lines
/// past the staff, and its accidental in the accent to the left.
pub(super) fn staff<D>(d: &mut D, step: f32, accidental: Accidental)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (cy, gap, nx) = (theme::ARC_CY, theme::STAFF_GAP, theme::STAFF_NOTE_X);
    for k in -1..=1 {
        draw::fill_rect(
            d,
            theme::STAFF_X,
            cy + k * gap,
            theme::STAFF_W,
            1,
            theme::MID,
        );
    }
    let y = staff_row(cy - libm::roundf(step * (gap / 2) as f32) as i32);
    let reach = libm::roundf(libm::fabsf(step)) as i32;
    let side = if step < 0.0 { -1 } else { 1 };
    for s in (4..=reach).step_by(2) {
        draw::fill_rect(
            d,
            nx - 10,
            staff_row(cy - side * s * gap / 2),
            21,
            1,
            theme::MID,
        );
    }
    draw::round_rect(d, nx - 6, y - gap / 2, 13, gap + 1, 4, theme::ACCENT);
    let (ax, c) = (nx - 16, theme::ACCENT);
    match accidental {
        Accidental::Natural => {}
        Accidental::Sharp => {
            draw::fill_rect(d, ax - 2, y - 7, 1, 15, c);
            draw::fill_rect(d, ax + 2, y - 7, 1, 15, c);
            draw::fill_rect(d, ax - 5, y - 3, 11, 2, c);
            draw::fill_rect(d, ax - 5, y + 2, 11, 2, c);
        }
        Accidental::Flat => {
            draw::fill_rect(d, ax - 2, y - 10, 1, 13, c);
            for (dx, dy, w) in FLAT_BOWL {
                draw::fill_rect(d, ax - 1 + dx, y + dy, w, 1, c);
            }
        }
    }
}

/// Row `y` of the STAFF, half a gap a step from its middle line, closed up
/// past `STAFF_KNEE` below it to a pixel a step.
pub fn staff_row(y: i32) -> i32 {
    let knee = theme::ARC_CY + theme::STAFF_KNEE;
    if y > knee {
        knee + (y - knee) / theme::STAFF_STEP
    } else {
        y
    }
}

/// The chorus braid in its box: a dry centre line, and `strands` strands
/// twisting round it, each a sine `turns` times along the box shifted by
/// `twist`; behind the line FAINT, in front ACCENT. MIX weighs the strands
/// against the line (1 to 3 px; the line INK2, MID or FAINT); DEPTH is the
/// swing. The focused param is marked: MODE a dot per strand at the left,
/// RATE a bead riding the twist, DEPTH the swing's bounds, MIX the line
/// in INK. Palette colours only, so the theme's ACCENT swap applies.
pub(super) fn braid<D>(d: &mut D, b: &Braid)
where
    D: DrawTarget<Color = Rgb565>,
{
    use crate::dsp::fast_sin;
    use core::f32::consts::{FRAC_PI_2, TAU};
    const STEP: i32 = 4;
    // FLANGER's moiré and PHASER's ray gun are bank 2's (ADR 0324); closed,
    // the braid.
    if crate::bank2::chorus(&mut crate::ui::tape_strip::On(d), b) {
        return;
    }
    // Strands kept 2 px inside the box, so their thickness never leaves it.
    let (x0, w, h) = (theme::BRAID_X + 2, theme::BRAID_W - 4, theme::BRAID_H);
    let cy = theme::BRAID_Y + h / 2;
    let amp = 3.0 + b.depth * (h / 2 - 7) as f32;
    let k = TAU * b.turns() / w as f32;
    let twist = b.twist();
    let level = ((b.mix * 3.0) as usize).min(2);
    let dry = match b.focus {
        Some(BraidPart::Mix) => theme::INK,
        _ => [theme::INK2, theme::MID, theme::FAINT][level],
    };
    draw::fill_rect(d, x0, cy, w, 1, dry);
    if b.focus == Some(BraidPart::Depth) {
        for x in (x0..x0 + w).step_by(4) {
            for y in [cy - amp as i32, cy + amp as i32] {
                draw::fill_rect(d, x, y, 1, 1, theme::MID);
            }
        }
    }
    let n = b.strands();
    let width = level as u32 + 1;
    let at = |s: usize, x: i32| {
        let a = k * x as f32 - twist + s as f32 * TAU / n.max(1) as f32;
        let y = cy + libm::roundf(amp * fast_sin(a)) as i32;
        (y, fast_sin(a + FRAC_PI_2) >= 0.0)
    };
    // Behind the line first, then in front.
    for front in [false, true] {
        let color = if front { theme::ACCENT } else { theme::FAINT };
        for s in 0..n {
            let mut prev = at(s, 0);
            for x in (STEP..=w).step_by(STEP as usize) {
                let next = at(s, x);
                if prev.1 == front {
                    let px = x0 + x - STEP;
                    draw::line(
                        d,
                        px,
                        prev.0,
                        (x0 + x).min(x0 + w - 1),
                        next.0,
                        color,
                        width,
                    );
                }
                prev = next;
            }
        }
    }
    match b.focus {
        Some(BraidPart::Mode) => {
            for s in 0..n.max(1) {
                let y = if n == 0 { cy } else { at(s, 0).0 };
                draw::dot(d, x0 + 2, y, 2, theme::INK);
            }
        }
        Some(BraidPart::Rate) if n > 0 => {
            // Where strand 0 crests: it travels as the twist does.
            let x = libm::fmodf((twist + FRAC_PI_2) / k, w as f32) as i32;
            draw::dot(d, x0 + x.clamp(2, w - 3), at(0, x).0, 2, theme::INK);
        }
        _ => {}
    }
}

/// The delay rings in their box: a source dot at the centre and a ring
/// per surviving repeat spreading from it, `spacing` apart. A repeat's
/// ring is ACCENT while it is at least 0.35 of the first, then MID; the
/// first `crisp` are solid, older ones dotted (dark TONE blurs sooner).
/// MIX weighs rings (1 to 3 px) against the source dot (3 to 1 px);
/// MECHANICS wobbles each ring, more as it grows; SAT thickens the newest;
/// REV dots the edge where the rings leave. The focused param is marked:
/// TIME ticks at each ring's radius, FDBK a dot per survivor along the
/// top, TONE the crisp rings in INK, MIX a ring round the source,
/// MECHANICS dots at the newest ring's wobble peaks, SAT the newest in INK
/// with a ring inside it, REV its dots in INK. Palette colours only, so the theme's ACCENT swap applies.
pub(super) fn rings<D>(d: &mut D, r: &Rings)
where
    D: DrawTarget<Color = Rgb565>,
{
    use crate::dsp::fast_sin;
    use core::f32::consts::{FRAC_PI_2, TAU};
    const N: usize = 24;
    let (w, h) = (theme::RINGS_W, theme::RINGS_H);
    let (cx, cy) = (theme::RINGS_X + w / 2, theme::RINGS_Y + h / 2);
    // Room for the wobble (3) and the thickest ring inside the box.
    let r_max = (h / 2 - 7) as f32;
    let unit: [(f32, f32); N] = core::array::from_fn(|i| {
        let a = i as f32 * TAU / N as f32;
        (fast_sin(a + FRAC_PI_2), fast_sin(a))
    });
    let level = ((r.mix * 3.0) as usize).min(2);
    let wobble = r.mech * 3.0;
    let wob_phase = r.wobble_phase();
    let ring = |d: &mut D, rad: f32, wob: f32, color: Rgb565, width: u32, dotted: bool| {
        let pt = |i: usize| {
            let (c, s) = unit[i % N];
            let a = i as f32 * TAU / N as f32;
            let rr = rad + wob * fast_sin(3.0 * a + wob_phase) * (rad / r_max);
            (
                cx + libm::roundf(rr * c) as i32,
                cy + libm::roundf(rr * s) as i32,
            )
        };
        for i in (0..N).filter(|i| !dotted || i % 2 == 0) {
            let (a, b) = (pt(i), pt(i + 1));
            draw::line(d, a.0, a.1, b.0, b.1, color, width);
        }
    };
    // The radii of the rings in the box, newest first.
    let mut radii = [0.0f32; 12];
    let mut alive = 0;
    for k in 0..r.survivors() {
        let rad = (r.age() + k as f32 * r.period()) * Rings::SPEED;
        if rad > r_max {
            break;
        }
        radii[alive] = rad;
        alive += 1;
    }
    for (k, &rad) in radii[..alive].iter().enumerate().rev() {
        if rad < 1.0 {
            continue;
        }
        let amp = libm::powf(r.fdbk, k as f32);
        let crisp = k < r.crisp();
        let ink = match r.focus {
            Some(RingsPart::Tone) => crisp,
            Some(RingsPart::Sat) => k == 0,
            _ => false,
        };
        let color = if ink {
            theme::INK
        } else if amp >= 0.35 {
            theme::ACCENT
        } else {
            theme::MID
        };
        let sat = if k == 0 {
            libm::roundf(r.sat * 2.0) as u32
        } else {
            0
        };
        ring(d, rad, wobble, color, level as u32 + 1 + sat, !crisp);
        if k == 0 && r.focus == Some(RingsPart::Sat) && rad > 4.0 {
            ring(d, rad - 3.0, wobble, theme::ACCENT, 1, true);
        }
    }
    match r.focus {
        // How many repeats survive: a dot each along the top.
        Some(RingsPart::Fdbk) => {
            for i in 0..r.survivors() as i32 {
                draw::fill_rect(
                    d,
                    theme::RINGS_X + 2 + 4 * i,
                    theme::RINGS_Y + 1,
                    2,
                    2,
                    theme::INK,
                );
            }
        }
        // Where the wobble peaks on the newest ring.
        Some(RingsPart::Mech) if alive > 0 => {
            for p in 0..3 {
                let a = (FRAC_PI_2 - wob_phase) / 3.0 + p as f32 * TAU / 3.0;
                // Kept inside the box: at most r_max + 3, a 2 px dot.
                let rr = (radii[0] + wobble * (radii[0] / r_max) + 3.0).min(r_max + 3.0);
                let (c, s) = (fast_sin(a + FRAC_PI_2), fast_sin(a));
                draw::fill_rect(
                    d,
                    cx + libm::roundf(rr * c) as i32,
                    cy + libm::roundf(rr * s) as i32,
                    2,
                    2,
                    theme::INK,
                );
            }
        }
        _ => {}
    }
    if r.focus == Some(RingsPart::Time) {
        for &rad in &radii[..alive] {
            draw::fill_rect(d, cx + rad as i32, theme::RINGS_Y + h - 4, 1, 3, theme::INK);
        }
    }
    let dots = libm::roundf(r.rev * 16.0) as usize;
    let rev = if r.focus == Some(RingsPart::Rev) {
        theme::INK
    } else {
        theme::MID
    };
    for i in 0..dots {
        let (c, s) = unit[i * N / 16];
        let edge = r_max + 4.0;
        draw::fill_rect(
            d,
            cx + libm::roundf(edge * c) as i32,
            cy + libm::roundf(edge * s) as i32,
            1,
            1,
            rev,
        );
    }
    let src = 3 - level as i32;
    draw::dot(d, cx, cy, src, theme::INK);
    if r.focus == Some(RingsPart::Mix) {
        draw::ring(d, cx, cy, src + 3, theme::INK, 1);
    }
}

/// The cube's twelve edges, by corner (bit 0 x, bit 1 y, bit 2 z).
const CUBE_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// A 0..255 grain, the same for the same frame, edge and piece.
fn grain(frame: u32, edge: usize, piece: i32) -> u32 {
    let mut h = frame
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add((edge as u32) << 16)
        .wrapping_add(piece as u32);
    h ^= h << 13;
    h ^= h >> 17;
    h ^= h << 5;
    h & 255
}

/// The reverb cube in its box: a wireframe room in perspective, tilted to
/// show its top, turning once in 16 s. Near edges (towards the viewer) in
/// ACCENT, 1 to 3 px by MIX; far edges 1 px, by DAMP ACCENT, MID, then
/// dotted MID, so the highs die in the back of the room. TIME trails up
/// to three afterimages behind the turn in FAINT; SMEAR jitters the far
/// corners by up to 2 px, a new random offset every 16 frames at RATE 0
/// down to every 4 at 1, so the back of the room wanders. The focused
/// param is marked: SIZE dots the corners, TIME draws the afterimages in
/// MID, DAMP the far edges in INK, MIX the near edges in INK, SMEAR dots
/// the far corners in INK and RATE in MID. Palette colours only, so the
/// The reverb's TAIL in the cube's box: a polyline of `tail_shape`, the
/// focused knob's columns in the accent, the playhead a dot on it.
pub(super) fn tail<D>(d: &mut D, t: &Tail)
where
    D: DrawTarget<Color = Rgb565>,
{
    let x0 = theme::CUBE_X + (theme::CUBE_W - TAIL_COLS as i32) / 2;
    let base = theme::CUBE_Y + theme::CUBE_H - 4;
    let h = theme::CUBE_H - 8;
    let at = |c: usize| (x0 + c as i32, base - t.shape[c] as i32 * h / 255);
    for c in 1..TAIL_COLS {
        let ((ax, ay), (bx, by)) = (at(c - 1), at(c));
        let lit = (t.accent.0 as usize..t.accent.1 as usize).contains(&c);
        let color = if lit { theme::ACCENT } else { theme::MID };
        draw::line(d, ax, ay, bx, by, color, 1);
    }
    if let Some(c) = t.head {
        let (x, y) = at((c as usize).min(TAIL_COLS - 1));
        draw::dot(d, x, y, 2, theme::INK);
    }
}

/// theme's ACCENT swap applies.
pub(super) fn cube<D>(d: &mut D, c: &Cube)
where
    D: DrawTarget<Color = Rgb565>,
{
    use crate::dsp::fast_sin;
    use core::f32::consts::FRAC_PI_2;
    /// Viewer distance, px: the perspective.
    const VIEW: f32 = 100.0;
    const TILT: f32 = 0.45;
    let (cx, cy) = (
        theme::CUBE_X + theme::CUBE_W / 2,
        theme::CUBE_Y + theme::CUBE_H / 2,
    );
    let s = c.half();
    let (tc, ts) = (fast_sin(TILT + FRAC_PI_2), fast_sin(TILT));
    let project = |turn: f32| -> [(i32, i32, f32); 8] {
        let (rc, rs) = (fast_sin(turn + FRAC_PI_2), fast_sin(turn));
        core::array::from_fn(|i| {
            let sign = |bit: usize| if i >> bit & 1 == 1 { s } else { -s };
            let (x, y, z) = (sign(0), sign(1), sign(2));
            let (x1, z1) = (x * rc + z * rs, -x * rs + z * rc);
            let (y2, z2) = (y * tc - z1 * ts, y * ts + z1 * tc);
            let k = VIEW / (VIEW - z2);
            (
                cx + libm::roundf(x1 * k) as i32,
                cy + libm::roundf(y2 * k) as i32,
                z2,
            )
        })
    };
    // An edge, or with `dotted` every other piece of about 3 px.
    let edge =
        |d: &mut D, p: &[(i32, i32, f32); 8], e: usize, color: Rgb565, width: u32, dotted: bool| {
            let ((ax, ay, _), (bx, by, _)) = (p[CUBE_EDGES[e].0], p[CUBE_EDGES[e].1]);
            if !dotted {
                draw::line(d, ax, ay, bx, by, color, width);
                return;
            }
            let n = ((ax - bx).abs().max((ay - by).abs()) / 3).max(1);
            for i in 0..n {
                if i % 2 == 1 {
                    continue;
                }
                let at = |t: i32| (ax + (bx - ax) * t / n, ay + (by - ay) * t / n);
                let ((x0, y0), (x1, y1)) = (at(i), at(i + 1));
                draw::line(d, x0, y0, x1, y1, color, width);
            }
        };
    let ghost = if c.focus == Some(CubePart::Time) {
        theme::MID
    } else {
        theme::FAINT
    };
    for k in (1..=c.trails()).rev() {
        let p = project(c.turn() - k as f32 * c.lag());
        for e in 0..CUBE_EDGES.len() {
            edge(d, &p, e, ghost, 1, false);
        }
    }
    let mut p = project(c.turn());
    let near =
        |p: &[(i32, i32, f32); 8], e: usize| p[CUBE_EDGES[e].0].2 + p[CUBE_EDGES[e].1].2 >= 0.0;
    let reach = 2.0 * c.smear;
    let hold = 16 - (12.0 * c.rate) as u32;
    if reach > 0.0 {
        for (i, v) in p.iter_mut().enumerate().filter(|(_, v)| v.2 < 0.0) {
            let jitter = |k: usize| {
                let g = grain(c.frame / hold, 14 + k, i as i32) as f32 / 127.5 - 1.0;
                libm::roundf(reach * g) as i32
            };
            (v.0, v.1) = (v.0 + jitter(0), v.1 + jitter(1));
        }
    }
    let damp = ((c.damp * 3.0) as usize).min(2);
    let far = match (c.focus, damp) {
        (Some(CubePart::Damp), _) => theme::INK,
        (_, 0) => theme::ACCENT,
        _ => theme::MID,
    };
    for e in (0..CUBE_EDGES.len()).filter(|&e| !near(&p, e)) {
        edge(d, &p, e, far, 1, damp == 2);
    }
    let weight = ((c.mix * 3.0) as u32).min(2) + 1;
    let front = if c.focus == Some(CubePart::Mix) {
        theme::INK
    } else {
        theme::ACCENT
    };
    for e in (0..CUBE_EDGES.len()).filter(|&e| near(&p, e)) {
        edge(d, &p, e, front, weight, false);
    }
    match c.focus {
        Some(CubePart::Size) => {
            for &(x, y, _) in &p {
                draw::fill_rect(d, x - 1, y - 1, 2, 2, theme::INK);
            }
        }
        Some(part @ (CubePart::Smear | CubePart::Rate)) => {
            let dot = if part == CubePart::Smear {
                theme::INK
            } else {
                theme::MID
            };
            for &(x, y, _) in p.iter().filter(|v| v.2 < 0.0) {
                draw::fill_rect(d, x - 1, y - 1, 2, 2, dot);
            }
        }
        _ => {}
    }
}
