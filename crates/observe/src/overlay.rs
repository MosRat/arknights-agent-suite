//! Annotated RGB screenshots from the same frame used for timing.
use crate::{
    clock::Observation,
    data::StageData,
    projection::{Pixel, Projection, ViewMode},
    vision::{FrameView, Slot, SlotState},
};
use arknights_plan::TileKind;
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

impl Canvas {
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
    let map = match overlay {
        OverlayMode::TileGrid | OverlayMode::Full => stage,
        _ => None,
    };
    render(
        observation,
        map,
        view,
        if overlay == OverlayMode::Full {
            slots
        } else {
            &[]
        },
        max_width,
        overlay != OverlayMode::None,
        overlay != OverlayMode::None && map.is_none(),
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
    render(observation, stage, mode, slots, max_width, overlay, false)
}

fn render(
    observation: &Observation,
    stage: Option<&StageData>,
    mode: ViewMode,
    slots: &[Slot],
    max_width: Option<u32>,
    overlay: bool,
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
    if let Some(stage) = stage.filter(|_| overlay) {
        let projection = Projection::new(stage, width, height, mode).unwrap();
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
