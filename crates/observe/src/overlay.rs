//! Annotated RGB screenshots from the same frame used for timing.
use crate::{
    clock::Observation,
    data::StageData,
    projection::{Pixel, Projection, ViewMode},
    vision::{FrameView, Slot, SlotState},
};
use arknights_plan::{Direction, GridPos, TileKind};
use std::io;

struct Canvas {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}
impl Canvas {
    fn put(&mut self, x: i64, y: i64, color: [u8; 3]) {
        if x >= 0 && y >= 0 && x < i64::from(self.width) && y < i64::from(self.height) {
            let i = 3 * (y as usize * self.width as usize + x as usize);
            self.rgb[i..i + 3].copy_from_slice(&color);
        }
    }
    fn line(&mut self, a: Pixel, b: Pixel, color: [u8; 3]) {
        // Clip parametrically before rasterizing; corners may project outside the client.
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for (p, q) in [
            (-dx, a.x),
            (dx, f64::from(self.width - 1) - a.x),
            (-dy, a.y),
            (dy, f64::from(self.height - 1) - a.y),
        ] {
            if p == 0. {
                if q < 0. {
                    return;
                }
            } else if p < 0. {
                lo = lo.max(q / p);
            } else {
                hi = hi.min(q / p);
            }
        }
        if lo > hi {
            return;
        }
        let steps = ((hi - lo) * dx.abs().max(dy.abs())).ceil().max(1.) as u32;
        for i in 0..=steps {
            let t = lo + (hi - lo) * f64::from(i) / f64::from(steps);
            self.put(
                (a.x + t * dx).round() as i64,
                (a.y + t * dy).round() as i64,
                color,
            );
        }
    }
    fn label(&mut self, point: Pixel, text: &str, color: [u8; 3], scale: i64) {
        if point.x < -200.
            || point.y < -20.
            || point.x >= self.width.into()
            || point.y >= self.height.into()
        {
            return;
        }
        let mut x = point.x.round() as i64;
        let y = point.y.round() as i64;
        for c in text.bytes() {
            for (row, bits) in glyph(c.to_ascii_uppercase()).iter().enumerate() {
                for col in 0..4 {
                    let ink = if col < 3 && bits & (4 >> col) != 0 {
                        color
                    } else {
                        [24, 28, 32]
                    };
                    for j in 0..scale {
                        for i in 0..scale {
                            self.put(x + col * scale + i, y + row as i64 * scale + j, ink);
                        }
                    }
                }
            }
            x += 4 * scale;
        }
    }
}

// Five 3-bit scanlines per glyph, drawn directly in the diagnostic overlay.
fn glyph(c: u8) -> [u8; 5] {
    match c {
        b'0' => [7, 5, 5, 5, 7],
        b'1' => [2, 6, 2, 2, 7],
        b'2' => [7, 1, 7, 4, 7],
        b'3' => [7, 1, 7, 1, 7],
        b'4' => [5, 5, 7, 1, 1],
        b'5' => [7, 4, 7, 1, 7],
        b'6' => [7, 4, 7, 5, 7],
        b'7' => [7, 1, 2, 2, 2],
        b'8' => [7, 5, 7, 5, 7],
        b'9' => [7, 5, 7, 1, 7],
        b'[' => [6, 4, 4, 4, 6],
        b']' => [3, 1, 1, 1, 3],
        b',' => [0, 0, 0, 2, 4],
        b'.' => [0, 0, 0, 0, 2],
        b'?' => [7, 1, 3, 0, 2],
        b'_' => [0, 0, 0, 0, 7],
        b'A' => [2, 5, 7, 5, 5],
        b'B' => [6, 5, 6, 5, 6],
        b'C' => [7, 4, 4, 4, 7],
        b'D' => [6, 5, 5, 5, 6],
        b'E' => [7, 4, 6, 4, 7],
        b'F' => [7, 4, 6, 4, 4],
        b'G' => [7, 4, 5, 5, 7],
        b'H' => [5, 5, 7, 5, 5],
        b'I' => [7, 2, 2, 2, 7],
        b'J' => [1, 1, 1, 5, 7],
        b'K' => [5, 5, 6, 5, 5],
        b'L' => [4, 4, 4, 4, 7],
        b'M' => [5, 7, 7, 5, 5],
        b'N' => [6, 5, 5, 5, 5],
        b'O' => [7, 5, 5, 5, 7],
        b'P' => [7, 5, 7, 4, 4],
        b'Q' => [7, 5, 5, 7, 1],
        b'R' => [6, 5, 6, 5, 5],
        b'S' => [7, 4, 7, 1, 7],
        b'T' => [7, 2, 2, 2, 2],
        b'U' => [5, 5, 5, 5, 7],
        b'V' => [5, 5, 5, 5, 2],
        b'W' => [5, 5, 7, 7, 5],
        b'X' => [5, 5, 2, 5, 5],
        b'Y' => [5, 5, 2, 2, 2],
        b'Z' => [7, 1, 2, 4, 7],
        _ => [0; 5],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayMode {
    None,
    UiGrid,
    TileGrid,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitOverlay {
    pub label: String,
    pub tile: GridPos,
    pub direction: Direction,
    pub covered_tiles: Vec<GridPos>,
    pub is_preview: bool,
}

impl Canvas {
    fn blend(&mut self, x: i64, y: i64, color: [u8; 3], alpha: f64) {
        if x >= 0 && y >= 0 && x < i64::from(self.width) && y < i64::from(self.height) {
            let i = 3 * (y as usize * self.width as usize + x as usize);
            let inv = 1.0 - alpha;
            for c in 0..3 {
                self.rgb[i + c] = (f64::from(self.rgb[i + c]) * inv + f64::from(color[c]) * alpha)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }

    fn fill_quad(&mut self, corners: [Pixel; 4], color: [u8; 3], alpha: f64) {
        let min_x = corners
            .iter()
            .map(|p| p.x.floor() as i64)
            .min()
            .unwrap_or(0)
            .max(0);
        let max_x = corners
            .iter()
            .map(|p| p.x.ceil() as i64)
            .max()
            .unwrap_or(-1)
            .min(i64::from(self.width) - 1);
        let min_y = corners
            .iter()
            .map(|p| p.y.floor() as i64)
            .min()
            .unwrap_or(0)
            .max(0);
        let max_y = corners
            .iter()
            .map(|p| p.y.ceil() as i64)
            .max()
            .unwrap_or(-1)
            .min(i64::from(self.height) - 1);
        for y in min_y..=max_y {
            let py = y as f64 + 0.5;
            for x in min_x..=max_x {
                let px = x as f64 + 0.5;
                if point_in_quad(px, py, corners) {
                    self.blend(x, y, color, alpha);
                }
            }
        }
    }

    fn arrow(&mut self, start: Pixel, end: Pixel, color: [u8; 3]) {
        self.line(start, end, color);
        let (dx, dy) = (end.x - start.x, end.y - start.y);
        let len = dx.hypot(dy);
        if len < 2.0 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let head = (len * 0.35).clamp(4.0, 14.0);
        let left = Pixel {
            x: end.x - ux * head - uy * (head * 0.6),
            y: end.y - uy * head + ux * (head * 0.6),
        };
        let right = Pixel {
            x: end.x - ux * head + uy * (head * 0.6),
            y: end.y - uy * head - ux * (head * 0.6),
        };
        self.line(end, left, color);
        self.line(end, right, color);
    }

    fn ui_grid(&mut self, scale: i64) {
        let color = [166, 196, 205];
        for tick in 1..10 {
            let fraction = f64::from(tick) / 10.;
            let x = (fraction * f64::from(self.width - 1)).round() as i64;
            let y = (fraction * f64::from(self.height - 1)).round() as i64;
            for row in 0..self.height {
                self.put(x, row.into(), color);
            }
            for col in 0..self.width {
                self.put(col.into(), y, color);
            }
        }
        for tick in 1..10 {
            let fraction = f64::from(tick) / 10.;
            let x = fraction * f64::from(self.width - 1);
            let y = fraction * f64::from(self.height - 1);
            let label = format!("0.{tick}");
            self.label(
                Pixel {
                    x,
                    y: (4 + 5 * scale) as f64,
                },
                &label,
                [255; 3],
                scale,
            );
            self.label(Pixel { x: 2., y }, &label, [255; 3], scale);
        }
    }
}

pub fn render_screen(
    observation: &Observation,
    stage: Option<&StageData>,
    view: ViewMode,
    slots: &[Slot],
    max_width: Option<u32>,
    overlay: OverlayMode,
) -> io::Result<Vec<u8>> {
    render_screen_with_units(observation, stage, view, slots, &[], max_width, overlay)
}

pub fn render_screen_with_units(
    observation: &Observation,
    stage: Option<&StageData>,
    view: ViewMode,
    slots: &[Slot],
    units: &[UnitOverlay],
    max_width: Option<u32>,
    overlay: OverlayMode,
) -> io::Result<Vec<u8>> {
    let draw_tile_grid =
        matches!(overlay, OverlayMode::TileGrid | OverlayMode::Full) && stage.is_some();
    let draw_stage = if draw_tile_grid || !units.is_empty() {
        stage
    } else {
        None
    };
    render(
        observation,
        draw_stage,
        view,
        if overlay == OverlayMode::Full {
            slots
        } else {
            &[]
        },
        units,
        max_width,
        overlay != OverlayMode::None,
        draw_tile_grid,
        overlay != OverlayMode::None && !draw_tile_grid,
    )
}

pub fn annotated_png(
    observation: &Observation,
    stage: Option<&StageData>,
    mode: ViewMode,
    slots: &[Slot],
    max_width: Option<u32>,
) -> io::Result<Vec<u8>> {
    screen_png(observation, stage, mode, slots, max_width, true)
}

pub fn screen_png(
    observation: &Observation,
    stage: Option<&StageData>,
    mode: ViewMode,
    slots: &[Slot],
    max_width: Option<u32>,
    overlay: bool,
) -> io::Result<Vec<u8>> {
    render(
        observation,
        stage,
        mode,
        slots,
        &[],
        max_width,
        overlay,
        overlay,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn render(
    observation: &Observation,
    stage: Option<&StageData>,
    mode: ViewMode,
    slots: &[Slot],
    units: &[UnitOverlay],
    max_width: Option<u32>,
    overlay: bool,
    draw_tile_grid: bool,
    ui_grid: bool,
) -> io::Result<Vec<u8>> {
    let frame = &observation.frame;
    let view = FrameView::new(frame)?;
    let width = max_width.unwrap_or(frame.width).min(frame.width);
    if width == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "max_width must be positive",
        ));
    }
    let height = ((u64::from(frame.height) * u64::from(width) + u64::from(frame.width) / 2)
        / u64::from(frame.width))
    .max(1) as u32;
    let mut canvas = Canvas {
        width,
        height,
        rgb: vec![0; width as usize * height as usize * 3],
    };
    let offsets: Vec<_> = (0..width)
        .map(|x| {
            (u64::from(x) * u64::from(frame.width) / u64::from(width)) as usize * view.channels()
        })
        .collect();
    for (y, line) in canvas.rgb.chunks_exact_mut(width as usize * 3).enumerate() {
        let sy = (y as u64 * u64::from(frame.height) / u64::from(height)) as u32;
        let row = view.row(sy);
        for (pixel, &offset) in line.as_chunks_mut::<3>().0.iter_mut().zip(&offsets) {
            *pixel = view.row_rgb(row, offset);
        }
    }
    let scale = i64::from((height / 400).clamp(1, 4));
    if ui_grid {
        canvas.ui_grid(scale);
    }
    if let Some(stage) = stage.filter(|_| draw_tile_grid || !units.is_empty())
        && let Some(projection) = Projection::new(stage, width, height, mode)
    {
        if draw_tile_grid {
            for (&pos, &kind) in &stage.map.tiles {
                let color = match kind {
                    TileKind::Ground => [90, 215, 155],
                    TileKind::High => [245, 200, 90],
                    TileKind::DoorRed => [255, 68, 64],
                    TileKind::DoorBlue => [58, 151, 255],
                    TileKind::Device => [205, 140, 255],
                    TileKind::Forbidden => [125, 125, 125],
                };
                if let Some(c) = projection.tile_corners(pos) {
                    for i in 0..4 {
                        canvas.line(c[i], c[(i + 1) % 4], color);
                    }
                }
                if let Some(p) = projection.tile_center(pos) {
                    let mark = match kind {
                        TileKind::DoorRed => "R",
                        TileKind::DoorBlue => "B",
                        _ => "",
                    };
                    let label = format!("{mark}[{},{}]", pos.x, pos.y);
                    canvas.label(
                        Pixel {
                            x: p.x - 2. * scale as f64 * label.len() as f64,
                            y: p.y,
                        },
                        &label,
                        color,
                        scale,
                    );
                }
            }
        }
        for unit in units {
            let (fill, border) = if unit.is_preview {
                ([255, 145, 50], [255, 210, 90])
            } else {
                ([60, 205, 255], [140, 240, 255])
            };
            for &pos in &unit.covered_tiles {
                if let Some(c) = projection.tile_corners(pos) {
                    canvas.fill_quad(c, fill, if unit.is_preview { 0.28 } else { 0.20 });
                    for i in 0..4 {
                        canvas.line(c[i], c[(i + 1) % 4], border);
                    }
                }
            }
            if let Some(center) = projection.tile_center(unit.tile) {
                if let Some(corners) = projection.tile_corners(unit.tile) {
                    let edge_mid = match unit.direction {
                        Direction::Up => Some((corners[0], corners[1])),
                        Direction::Right => Some((corners[1], corners[2])),
                        Direction::Down => Some((corners[2], corners[3])),
                        Direction::Left => Some((corners[3], corners[0])),
                        Direction::None => None,
                    };
                    if let Some((a, b)) = edge_mid {
                        let edge = Pixel {
                            x: (a.x + b.x) * 0.5,
                            y: (a.y + b.y) * 0.5,
                        };
                        let tip = Pixel {
                            x: center.x + (edge.x - center.x) * 0.85,
                            y: center.y + (edge.y - center.y) * 0.85,
                        };
                        canvas.arrow(center, tip, border);
                    }
                }
                if !unit.label.is_empty() {
                    let text: String = unit
                        .label
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '[' | ']' | '?'))
                        .take(12)
                        .collect();
                    if !text.is_empty() {
                        canvas.label(
                            Pixel {
                                x: center.x - 2. * scale as f64 * text.len() as f64,
                                y: center.y - 6. * scale as f64,
                            },
                            &text,
                            border,
                            scale,
                        );
                    }
                }
            }
        }
    }
    let ratio = f64::from(width) / f64::from(frame.width);
    for slot in slots.iter().filter(|_| overlay) {
        let r = slot.rect;
        let a = Pixel {
            x: f64::from(r.x) * ratio,
            y: f64::from(r.y) * ratio,
        };
        let b = Pixel {
            x: a.x + f64::from(r.width) * ratio - 1.,
            y: a.y,
        };
        let (state, color) = match slot.state {
            SlotState::Occupied => ("CARD", [110, 255, 150]),
            SlotState::Empty => ("EMPTY", [180; 3]),
            SlotState::Cooling => ("CD", [255, 140, 100]),
            SlotState::Unknown => ("?", [255, 220, 100]),
        };
        canvas.line(a, b, color);
        canvas.label(
            Pixel {
                x: a.x,
                y: a.y + 2.,
            },
            &format!("{} {state}", slot.index),
            color,
            scale,
        );
    }
    let status = format!(
        "FRAME {}  {}",
        observation.sample.elapsed_frames,
        observation.sample.battle_state.as_str()
    );
    if overlay {
        canvas.label(Pixel { x: 2., y: 2. }, &status, [255; 3], scale);
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_deflate_compression(png::DeflateCompression::Level(1));
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&canvas.rgb)?;
        writer.finish()?;
    }
    Ok(bytes)
}

fn point_in_quad(px: f64, py: f64, c: [Pixel; 4]) -> bool {
    let mut pos = false;
    let mut neg = false;
    for i in 0..4 {
        let a = c[i];
        let b = c[(i + 1) % 4];
        let cross = (b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x);
        if cross > 0.0 {
            pos = true;
        } else if cross < 0.0 {
            neg = true;
        }
        if pos && neg {
            return false;
        }
    }
    true
}
