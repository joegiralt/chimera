// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `annotate-shots`: the manual's screenshots with numbered yellow markers.
//! Each marker's tip is found from the screen's own pixels: the header, the
//! focused cell, its glyph, the hint, the picture band, the cells and the
//! footer or chain map. Prints each picture's numbered list to fill in.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufWriter, Cursor};
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::Deserialize;

type Rgb = [u8; 3];

/// The unit's screen, and the canvas it is pasted on at twice its size.
const SCREEN: Size = Size {
    width: 240,
    height: 320,
};
const CANVAS: Size = Size {
    width: 620,
    height: 698,
};
const PASTE: CanvasPoint = CanvasPoint { x: 70, y: 36 };
/// The margins' discs.
const LEFT_X: i32 = 34;
const RIGHT_X: i32 = 586;

const GROUND: Rgb = [58, 58, 58];
const YELLOW: Rgb = [242, 194, 48];
const EDGE: Rgb = [40, 40, 40];
/// A disc's radius; a tip nearer than `LEADER_FROM` has no leader.
const DISC: i32 = 14;
const LEADER_FROM: i32 = 16;

/// The markers' discs, 1 to 20, one under the other on `GROUND`, as Pillow
/// drew them (DejaVu Sans Bold, 18 px): no font is needed here.
const STAMPS: &[u8] = include_bytes!("shots/numbers.png");
const STAMP: i32 = 31;
const MOST: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Size {
    width: i32,
    height: i32,
}

/// A pixel of the unit's screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScreenPoint {
    x: i32,
    y: i32,
}

/// A pixel of the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "(i32, i32)")]
struct CanvasPoint {
    x: i32,
    y: i32,
}

impl From<(i32, i32)> for CanvasPoint {
    fn from((x, y): (i32, i32)) -> Self {
        CanvasPoint { x, y }
    }
}

impl ScreenPoint {
    fn on_canvas(self) -> CanvasPoint {
        CanvasPoint {
            x: PASTE.x + 2 * self.x,
            y: PASTE.y + 2 * self.y,
        }
    }
}

/// An RGB picture, row by row.
struct Picture {
    size: Size,
    pixels: Vec<Rgb>,
}

impl Picture {
    fn filled(size: Size, with: Rgb) -> Picture {
        let count = usize::try_from(size.width * size.height).expect("a size is positive");
        Picture {
            size,
            pixels: vec![with; count],
        }
    }

    /// None: off the picture.
    fn at(&self, x: i32, y: i32) -> Option<usize> {
        let inside = (0..self.size.width).contains(&x) && (0..self.size.height).contains(&y);
        inside.then(|| usize::try_from(y * self.size.width + x).expect("inside"))
    }

    fn get(&self, x: i32, y: i32) -> Option<Rgb> {
        self.at(x, y).map(|at| self.pixels[at])
    }

    fn put(&mut self, x: i32, y: i32, ink: Rgb) {
        if let Some(at) = self.at(x, y) {
            self.pixels[at] = ink;
        }
    }
}

/// The unit's screen, parsed: always `SCREEN`'s size.
struct Screen(Picture);

impl Screen {
    /// A binary PPM, as `SCREEN_DUMP` writes them.
    fn from_ppm(bytes: &[u8]) -> Result<Screen, String> {
        let head = format!("P6\n{} {}\n255\n", SCREEN.width, SCREEN.height);
        let body = bytes
            .strip_prefix(head.as_bytes())
            .ok_or("not a 240 x 320 binary PPM")?;
        let mut screen = Picture::filled(SCREEN, [0; 3]);
        if body.len() != screen.pixels.len() * 3 {
            return Err("a cut or overlong PPM".into());
        }
        for (pixel, rgb) in screen.pixels.iter_mut().zip(body.as_chunks::<3>().0) {
            *pixel = *rgb;
        }
        Ok(Screen(screen))
    }

    /// The pixels of `xs` by `ys` that `ink` takes, row by row.
    fn lit(&self, xs: Range<i32>, ys: Range<i32>, ink: fn(Rgb) -> bool) -> Vec<ScreenPoint> {
        ys.flat_map(|y| xs.clone().map(move |x| ScreenPoint { x, y }))
            .filter(|at| self.0.get(at.x, at.y).is_some_and(ink))
            .collect()
    }
}

fn peak(rgb: Rgb) -> u8 {
    rgb.into_iter().max().unwrap_or(0)
}

fn bright(rgb: Rgb) -> bool {
    peak(rgb) > 90
}

fn faint(rgb: Rgb) -> bool {
    peak(rgb) > 60
}

fn teal([red, green, blue]: Rgb) -> bool {
    green > 150 && blue > 150 && red < 170
}

/// Columns further apart than this are not one value.
const GAP: i32 = 4;

/// Where a cell's value ends: its first run of lit columns, so what a page
/// draws beside the value (PRISM ALL's bars) is not taken for more value.
fn value_end(points: &[ScreenPoint]) -> Option<i32> {
    let mut columns: Vec<i32> = points.iter().map(|point| point.x).collect();
    columns.sort_unstable();
    columns.dedup();
    let first = *columns.first()?;
    let run = columns
        .windows(2)
        .take_while(|pair| pair[1] - pair[0] <= GAP);
    Some(run.last().map_or(first, |pair| pair[1]))
}

/// The spot nearest `want`, inside the cell at `left`, where a disc and a
/// pixel round it cover nothing drawn; None when there is none.
fn clear_spot(screen: &Screen, want: ScreenPoint, left: i32) -> Option<ScreenPoint> {
    let reach = DISC / 2 + 1;
    let covers = |at: &ScreenPoint| {
        let xs = at.x - reach..at.x + reach + 1;
        !screen
            .lit(xs, at.y - reach..at.y + reach + 1, faint)
            .is_empty()
    };
    let mut spots: Vec<ScreenPoint> = (left + reach..=want.x + 2)
        .flat_map(|x| (want.y - 4..=want.y + 4).map(move |y| ScreenPoint { x, y }))
        .collect();
    spots.sort_by_key(|at| (at.x - want.x).pow(2) + (at.y - want.y).pow(2));
    spots.into_iter().find(|at| !covers(at))
}

/// The mean of some points; None of none.
fn centre(points: &[ScreenPoint]) -> Option<(f64, f64)> {
    let (mut x, mut y, mut count) = (0.0, 0.0, 0.0);
    for at in points {
        x += f64::from(at.x);
        y += f64::from(at.y);
        count += 1.0;
    }
    (count > 0.0).then(|| (x / count, y / count))
}

/// The point nearest `(x, y)`, the first of equals.
fn nearest(points: &[ScreenPoint], (x, y): (f64, f64)) -> Option<ScreenPoint> {
    let away = |at: &ScreenPoint| (f64::from(at.x) - x).powi(2) + (f64::from(at.y) - y).powi(2);
    points
        .iter()
        .copied()
        .min_by(|one, other| away(one).total_cmp(&away(other)))
}

fn leftmost(points: &[ScreenPoint]) -> Option<i32> {
    points.iter().map(|at| at.x).min()
}

fn rightmost(points: &[ScreenPoint]) -> Option<i32> {
    points.iter().map(|at| at.x).max()
}

/// The margin a disc stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
enum Side {
    #[serde(rename = "L")]
    Left,
    #[serde(rename = "R")]
    Right,
}

/// A disc, what it points at and what that is. A disc on its own tip has
/// no leader.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Marker {
    disc: CanvasPoint,
    tip: CanvasPoint,
    role: String,
}

impl Marker {
    /// In the margin, `lower` canvas pixels below its tip.
    fn beside(side: Side, tip: ScreenPoint, lower: i32, role: &str) -> Marker {
        let tip = tip.on_canvas();
        let x = match side {
            Side::Left => LEFT_X,
            Side::Right => RIGHT_X,
        };
        Marker {
            disc: CanvasPoint {
                x,
                y: tip.y + lower,
            },
            tip,
            role: role.into(),
        }
    }
}

/// Which frame a page has: SETTINGS' breadcrumb and footer, or a Part's
/// (the MIXER's, ORBIT's) header and chain map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    Settings,
    Chain,
}

/// Whether the screen's own pixels place a group of markers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Finding {
    #[default]
    Auto,
    None,
}

/// One picture of jobs.json, as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    src: PathBuf,
    /// No markers at all.
    #[serde(default)]
    plain: bool,
    /// The focused cell, its glyph, the hint and the picture band.
    #[serde(default)]
    upper: Finding,
    #[serde(default)]
    cells: Finding,
    /// More markers, after the upper ones: side, screen x and y, role.
    #[serde(default)]
    extra: Vec<(Side, i32, i32, String)>,
    /// And after the cells.
    #[serde(default)]
    lower_extra: Vec<(Side, i32, i32, String)>,
    /// Every marker by hand instead: disc x and y, tip x and y, on the canvas.
    #[serde(default)]
    markers: Vec<(i32, i32, i32, i32)>,
    #[serde(default)]
    roles: Vec<String>,
}

fn by_hand(list: &[(Side, i32, i32, String)]) -> impl Iterator<Item = Marker> {
    list.iter()
        .map(|&(side, x, y, ref role)| Marker::beside(side, ScreenPoint { x, y }, 0, role))
}

impl Job {
    fn find(&self, name: &str, screen: &Screen) -> Result<Vec<Marker>, String> {
        if self.plain {
            return Ok(Vec::new());
        }
        if self.markers.len() != self.roles.len() {
            return Err(format!("{name}: a role for each marker"));
        }
        if !self.markers.is_empty() {
            let placed = self.markers.iter().zip(&self.roles);
            return Ok(placed
                .map(|(&(disc_x, disc_y, tip_x, tip_y), role)| Marker {
                    disc: (disc_x, disc_y).into(),
                    tip: (tip_x, tip_y).into(),
                    role: role.clone(),
                })
                .collect());
        }
        let frame = if name.starts_with("settings_") {
            Frame::Settings
        } else {
            Frame::Chain
        };
        let mut found = vec![header(screen, frame)];
        if self.upper == Finding::Auto {
            found.extend(upper(screen));
        }
        found.extend(by_hand(&self.extra));
        if self.cells == Finding::Auto {
            found.extend(cells(screen, frame));
        }
        found.extend(by_hand(&self.lower_extra));
        found.extend(match frame {
            Frame::Settings => footer(screen),
            Frame::Chain => chain_map(screen),
        });
        Ok(found)
    }
}

fn header(screen: &Screen, frame: Frame) -> Marker {
    let x = leftmost(&screen.lit(2..238, 8..22, bright)).unwrap_or(8) + 1;
    let role = match frame {
        Frame::Settings => "Header: where you are in SETTINGS",
        Frame::Chain => "Header: Part (or ring, scene), Sound and page",
    };
    Marker::beside(Side::Left, ScreenPoint { x, y: 15 }, 0, role)
}

/// The focus band and the picture band; on a page with neither, its picture.
fn upper(screen: &Screen) -> Vec<Marker> {
    let label = screen.lit(4..120, 36..50, bright).len();
    let value = screen.lit(4..150, 55..100, bright).len();
    let value_left = leftmost(&screen.lit(4..150, 58..98, bright));
    match value_left {
        Some(left) if label > 50 && value > 120 => focus_band(screen, left),
        _ => page_picture(screen).into_iter().collect(),
    }
}

fn page_picture(screen: &Screen) -> Option<Marker> {
    let art = screen.lit(4..236, 24..182, bright);
    let tip = nearest(&art, centre(&art)?)?;
    let side = if tip.x < 120 { Side::Left } else { Side::Right };
    Some(Marker::beside(side, tip, 0, "The page's picture"))
}

fn focus_band(screen: &Screen, value_left: i32) -> Vec<Marker> {
    let mut found = Vec::new();
    // The value's middle row, by its first character's ink.
    let ink = screen.lit(value_left..value_left + 25, 55..101, bright);
    let y = ink.get(ink.len() / 2).map_or(78, |at| at.y);
    let tip = ScreenPoint {
        x: value_left + 2,
        y,
    };
    found.push(Marker::beside(
        Side::Left,
        tip,
        0,
        "Focused cell, large: its name and value",
    ));

    // The glyph: past the first gap of ten dark columns after the value.
    let mut columns: Vec<i32> = screen
        .lit(value_left..238, 52..104, bright)
        .iter()
        .map(|at| at.x)
        .collect();
    columns.sort_unstable();
    columns.dedup();
    let glyph_left = columns
        .windows(2)
        .find(|pair| pair[1] - pair[0] > 10 && pair[1] >= 150)
        .map(|pair| pair[1]);
    let glyph = glyph_left.map_or_else(Vec::new, |left| screen.lit(left..238, 24..104, bright));
    if glyph.len() > 30
        && let Some(tip) = centre(&glyph).and_then(|middle| nearest(&glyph, middle))
    {
        found.push(Marker::beside(
            Side::Right,
            tip,
            0,
            "The focused cell's glyph",
        ));
    }

    let hint = screen.lit(4..236, 105..118, bright);
    if hint.len() > 20
        && let Some(left) = leftmost(&hint)
    {
        let tip = ScreenPoint {
            x: left + 1,
            y: 111,
        };
        found.push(Marker::beside(Side::Left, tip, 0, "Focus-band hint line"));
    }

    let band = screen.lit(4..236, 119..180, faint);
    if band.len() > 40
        && let Some(tip) = nearest(&band, (40.0, 150.0))
    {
        found.push(Marker::beside(Side::Left, tip, 6, "The picture band"));
    }
    found
}

/// The six cells: each one's column, and its label's and value's rows.
const COLUMNS: [(i32, &str); 3] = [(6, "left"), (80, "middle"), (154, "right")];
const ROWS: [(Range<i32>, Range<i32>, &str); 2] =
    [(186..199, 200..216, "top"), (222..235, 236..252, "bottom")];

/// A disc on each cell that has a label, beside its value or under it.
fn cells(screen: &Screen, frame: Frame) -> Vec<Marker> {
    let names = match frame {
        Frame::Settings => ["A", "B", "C", "D", "E", "F"],
        Frame::Chain => ["1", "2", "3", "4", "5", "6"],
    };
    let places = ROWS
        .iter()
        .flat_map(|row| COLUMNS.iter().map(move |column| (row, column)));
    names
        .iter()
        .zip(places)
        .filter_map(|(name, ((label, value, row), &(left, column)))| {
            if screen.lit(left..left + 66, label.clone(), bright).len() <= 12 {
                return None;
            }
            let lit = screen.lit(left..left + 72, value.clone(), bright);
            let end = rightmost(&lit).unwrap_or(left);
            let beside = ScreenPoint {
                x: left + 65,
                y: i32::midpoint(value.start, value.end),
            };
            let under = ScreenPoint {
                x: (end - 2).min(left + 64),
                y: value.end + 3,
            };
            let placed = if end < left + 57 { beside } else { under };
            // Beside a short value, clear of anything drawn there (ALL's bars).
            let at = if value_end(&lit).is_some_and(|value_end| value_end < left + 57) {
                clear_spot(screen, beside, left).unwrap_or(placed)
            } else {
                placed
            }
            .on_canvas();
            Some(Marker {
                disc: at,
                tip: at,
                role: format!("Cell {name} ({row} {column}): LABEL"),
            })
        })
        .collect()
}

fn footer(screen: &Screen) -> Vec<Marker> {
    let mut found = Vec::new();
    let project = screen.lit(4..236, 278..296, bright);
    if project.len() > 12
        && let Some(left) = leftmost(&project)
    {
        let tip = ScreenPoint {
            x: left + 1,
            y: 287,
        };
        found.push(Marker::beside(
            Side::Left,
            tip,
            0,
            "Footer: the project and its state",
        ));
    }
    let keys = screen.lit(4..236, 297..318, bright);
    if keys.len() > 12
        && let Some(right) = rightmost(&keys)
    {
        let tip = ScreenPoint {
            x: right - 1,
            y: 307,
        };
        found.push(Marker::beside(
            Side::Right,
            tip,
            0,
            "Footer: the keys this page answers to",
        ));
    }
    found
}

fn chain_map(screen: &Screen) -> Vec<Marker> {
    let mut found = Vec::new();
    let node = screen.lit(4..236, 266..294, teal);
    if node.len() > 30
        && let Some((middle, _)) = centre(&node)
    {
        let (side, x) = if middle < 120.0 {
            (Side::Left, middle - 18.0)
        } else {
            (Side::Right, middle + 18.0)
        };
        let tip = nearest(&node, (x, 279.0));
        found.extend(tip.map(|tip| Marker::beside(side, tip, 0, "Chain map: this node lit")));
    }
    if let Some(x) = rightmost(&screen.lit(4..236, 314..320, teal)) {
        let tip = ScreenPoint { x, y: 317 };
        found.push(Marker::beside(
            Side::Right,
            tip,
            0,
            "Sub-page row: this sub-page underlined",
        ));
    }
    found
}

/// The screen at twice its size on the canvas, and its markers.
fn draw(screen: &Screen, markers: &[Marker], stamps: &Picture) -> Result<Picture, String> {
    if markers.len() > MOST {
        return Err(format!("{} markers: {MOST} at most", markers.len()));
    }
    let mut canvas = Picture::filled(CANVAS, GROUND);
    for y in 0..SCREEN.height * 2 {
        for x in 0..SCREEN.width * 2 {
            let ink = screen.0.get(x / 2, y / 2).expect("on the screen");
            canvas.put(PASTE.x + x, PASTE.y + y, ink);
        }
    }
    for (marker, top) in markers
        .iter()
        .zip((0..).step_by(STAMP.unsigned_abs() as usize))
    {
        let (disc, tip) = (marker.disc, marker.tip);
        let (across, down) = (tip.x - disc.x, tip.y - disc.y);
        if across.pow(2) + down.pow(2) > LEADER_FROM.pow(2) {
            leader(&mut canvas, disc, tip);
            dot(&mut canvas, tip);
        }
        for y in 0..STAMP {
            for x in 0..STAMP {
                let ink = stamps.get(x, top + y).expect("a stamp a marker");
                if ink != GROUND {
                    canvas.put(disc.x - STAMP / 2 + x, disc.y - STAMP / 2 + y, ink);
                }
            }
        }
    }
    Ok(canvas)
}

/// From the disc's edge to the tip, as Pillow draws a line of width 2: two
/// rows when level, else one pixel thick, each row's run reaching the next
/// row's x on the disc's side.
fn leader(canvas: &mut Picture, disc: CanvasPoint, tip: CanvasPoint) {
    let (across, down) = (f64::from(tip.x - disc.x), f64::from(tip.y - disc.y));
    let long = across.hypot(down);
    let edge = |from: i32, way: f64| (f64::from(from) + f64::from(DISC) * way / long) as i32;
    let start = CanvasPoint {
        x: edge(disc.x, across),
        y: edge(disc.y, down),
    };
    let before = if tip.x > disc.x { -1 } else { 1 };
    if start.y == tip.y {
        for x in start.x.min(tip.x)..=start.x.max(tip.x) {
            canvas.put(x, tip.y, YELLOW);
            canvas.put(x, tip.y - before, YELLOW);
        }
        return;
    }
    let (top, bottom) = (start.y.min(tip.y), start.y.max(tip.y));
    let slope = f64::from(tip.x - start.x) / f64::from(tip.y - start.y);
    let x_at = |y: i32| f64::from(start.x) + slope * f64::from(y.clamp(top, bottom) - start.y);
    for y in top..=bottom {
        let (one, other) = (x_at(y), x_at(y + before));
        let first = (one.min(other) + 0.5).floor() as i32;
        let last = (one.max(other) - 0.5).ceil() as i32;
        for x in first..=last {
            canvas.put(x, y, YELLOW);
        }
    }
}

/// The dot at a leader's tip, edged.
fn dot(canvas: &mut Picture, tip: CanvasPoint) {
    const ROWS: [&[u8; 7]; 7] = [
        b"  ###  ", b" #...# ", b"#.....#", b"#.....#", b"#.....#", b" #...# ", b"  ###  ",
    ];
    for (row, y) in ROWS.iter().zip(tip.y - 3..) {
        for (mark, x) in row.iter().zip(tip.x - 3..) {
            match mark {
                b'#' => canvas.put(x, y, EDGE),
                b'.' => canvas.put(x, y, YELLOW),
                _ => {}
            }
        }
    }
}

/// An 8-bit RGB PNG.
fn read_png(bytes: &[u8]) -> Result<Picture, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut raw = vec![0; reader.output_buffer_size().ok_or("a huge PNG")?];
    let info = reader.next_frame(&mut raw).map_err(|e| e.to_string())?;
    if info.color_type != png::ColorType::Rgb {
        return Err(format!("{:?}, not RGB", info.color_type));
    }
    let side = |len: u32| i32::try_from(len).map_err(|_| "a huge PNG".to_string());
    let size = Size {
        width: side(info.width)?,
        height: side(info.height)?,
    };
    let pixels = raw.as_chunks::<3>().0.to_vec();
    Ok(Picture { size, pixels })
}

/// `picture` as a PNG: indexed when 256 colours hold it, else RGB.
fn write_png(picture: &Picture, to: &Path) -> Result<(), String> {
    let mut palette = BTreeMap::new();
    let mut indices = Vec::with_capacity(picture.pixels.len());
    for &pixel in &picture.pixels {
        let next = palette.len();
        indices.push(*palette.entry(pixel).or_insert(next));
    }
    let file = fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let side = |len: i32| u32::try_from(len).expect("a size is positive");
    let mut encoder = png::Encoder::new(
        BufWriter::new(file),
        side(picture.size.width),
        side(picture.size.height),
    );
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let indexed: Result<Vec<u8>, _> = indices.into_iter().map(u8::try_from).collect();
    let data = match indexed {
        Ok(indices) => {
            let mut colours = vec![[0; 3]; palette.len()];
            for (rgb, at) in palette {
                colours[at] = rgb;
            }
            encoder.set_color(png::ColorType::Indexed);
            encoder.set_palette(colours.concat());
            encoder.set_filter(png::Filter::NoFilter);
            indices
        }
        Err(_) => {
            encoder.set_color(png::ColorType::Rgb);
            picture.pixels.concat()
        }
    };
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&data).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}

/// `annotate-shots JOBS.json OUTDIR`: `OUTDIR/<name>.png` a job, and its
/// numbered list on stdout.
pub fn run(args: &[String]) -> Result<(), String> {
    let [jobs, out] = args else {
        return Err("annotate-shots JOBS.json OUTDIR".into());
    };
    let (jobs, out) = (Path::new(jobs), Path::new(out));
    let text = fs::read_to_string(jobs).map_err(|e| format!("{}: {e}", jobs.display()))?;
    let jobs: BTreeMap<String, Job> = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let stamps = read_png(STAMPS)?;
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    for (name, job) in &jobs {
        let bytes = fs::read(&job.src).map_err(|e| format!("{}: {e}", job.src.display()))?;
        let screen = Screen::from_ppm(&bytes).map_err(|e| format!("{}: {e}", job.src.display()))?;
        let markers = job.find(name, &screen)?;
        let picture = draw(&screen, &markers, &stamps).map_err(|e| format!("{name}: {e}"))?;
        write_png(&picture, &out.join(format!("{name}.png")))?;
        println!("## {name}.png\n");
        for (number, marker) in (1..).zip(&markers) {
            println!("{number}. {}", marker.role);
        }
        println!();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manual's CAMERA page: the simulator's screen, and the picture
    /// the Python annotator this replaces made of it.
    const CAMERA_SCREEN: &[u8] = include_bytes!("shots/camera_screen.png");
    const CAMERA_ANNOTATED: &[u8] = include_bytes!("shots/camera_annotated.png");

    fn job(json: &str) -> Job {
        serde_json::from_str(json).expect("a job")
    }

    fn camera() -> Screen {
        Screen(read_png(CAMERA_SCREEN).expect("the fixture"))
    }

    #[test]
    fn the_camera_page_is_the_pythons() {
        let found = job(r#"{"src": ""}"#)
            .find("settings_personal_camera", &camera())
            .expect("its markers");
        let roles: Vec<&str> = found.iter().map(|marker| marker.role.as_str()).collect();
        assert_eq!(
            roles,
            [
                "Header: where you are in SETTINGS",
                "Focused cell, large: its name and value",
                "The picture band",
                "Cell A (top left): LABEL",
                "Footer: the project and its state",
                "Footer: the keys this page answers to",
            ]
        );
        let ours = draw(&camera(), &found, &read_png(STAMPS).expect("the stamps")).expect("drawn");
        let theirs = read_png(CAMERA_ANNOTATED).expect("the fixture");
        assert_eq!(ours.size, theirs.size, "the canvas");
        // The Python kept 128 colours, so it rounds some of the discs' grey
        // edges; a pixel out of place is off by far more.
        let apart = |(one, other): (&Rgb, &Rgb)| {
            let steps = one
                .iter()
                .zip(other)
                .map(|(ours, theirs)| ours.abs_diff(*theirs));
            steps.max().unwrap_or(0)
        };
        let worst = ours.pixels.iter().zip(&theirs.pixels).map(apart).max();
        assert!(worst <= Some(3), "a channel {worst:?} from the Python's");
    }

    #[test]
    fn a_written_png_reads_back() {
        let path = std::env::temp_dir().join(format!("chimera-shots-{}.png", std::process::id()));
        let screen = camera().0;
        write_png(&screen, &path).expect("written");
        let back = read_png(&fs::read(&path).expect("read")).expect("a PNG");
        fs::remove_file(&path).expect("removed");
        assert_eq!(back.size, screen.size, "size");
        assert!(back.pixels == screen.pixels, "pixels");
    }

    #[test]
    fn a_bad_job_or_screen_is_refused() {
        let cut = b"P6\n240 320\n255\nabc";
        assert!(Screen::from_ppm(cut).is_err(), "a cut PPM");
        assert!(
            Screen::from_ppm(b"P5\n240 320\n255\n").is_err(),
            "a grey PGM"
        );
        let unnamed = job(r#"{"src": "", "markers": [[34, 60, 90, 60]]}"#);
        assert!(
            unnamed.find("page", &camera()).is_err(),
            "a marker without its role"
        );
        assert!(
            serde_json::from_str::<Job>(r#"{"src": "", "sells": "none"}"#).is_err(),
            "a typo"
        );
        let at = CanvasPoint { x: 34, y: 60 };
        let many = vec![
            Marker {
                disc: at,
                tip: at,
                role: String::new()
            };
            MOST + 1
        ];
        let stamps = read_png(STAMPS).expect("the stamps");
        assert!(
            draw(&camera(), &many, &stamps).is_err(),
            "more than the stamps"
        );
    }

    /// PRISM's ALL page draws bars beside a cell's value, where its disc
    /// would stand: the disc moves to a clear spot beside the value.
    #[test]
    fn a_cell_disc_stands_clear_of_what_is_drawn_beside_the_value() {
        let mut screen = Picture::filled(SCREEN, [0; 3]);
        let ink = [200, 200, 200];
        let fill = |screen: &mut Picture, xs: Range<i32>, ys: Range<i32>| {
            for y in ys {
                for x in xs.clone() {
                    screen.put(x, y, ink);
                }
            }
        };
        fill(&mut screen, 6..40, 188..196); // the label
        fill(&mut screen, 6..24, 202..214); // the value
        fill(&mut screen, 62..76, 204..222); // the bars
        let screen = Screen(screen);
        let found = cells(&screen, Frame::Chain);
        let [marker] = found.as_slice() else {
            panic!("one cell, one disc: {found:?}");
        };
        let centre = ScreenPoint {
            x: (marker.disc.x - PASTE.x) / 2,
            y: (marker.disc.y - PASTE.y) / 2,
        };
        let reach = DISC / 2;
        let under = screen.lit(
            centre.x - reach..centre.x + reach + 1,
            centre.y - reach..centre.y + reach + 1,
            faint,
        );
        assert!(under.is_empty(), "the disc at {centre:?} covers {under:?}");
    }
}
