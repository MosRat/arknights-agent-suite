//! Pixel regions use physical, top-down client coordinates.
use crate::{
    analysis::{roi::ui_edge_scale, scanner::PixelFormat},
    capture::CapturedFrame,
};
use std::{collections::BTreeMap, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A validated view over the capture buffer. Rows and channels are converted on access.
pub struct FrameView<'a> {
    frame: &'a CapturedFrame,
    channels: usize,
}
impl<'a> FrameView<'a> {
    pub fn new(frame: &'a CapturedFrame) -> io::Result<Self> {
        let channels = match frame.format {
            PixelFormat::Bgr => 3,
            _ => 4,
        };
        let len = (frame.width as usize)
            .checked_mul(frame.height as usize)
            .and_then(|n| n.checked_mul(channels));
        if frame.width == 0 || frame.height == 0 || len != Some(frame.pixels.len()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid packed capture dimensions",
            ));
        }
        Ok(Self { frame, channels })
    }
    pub fn rgb(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        if x >= self.frame.width || y >= self.frame.height {
            return None;
        }
        Some(self.row_rgb(self.row(y), x as usize * self.channels))
    }

    pub(crate) fn channels(&self) -> usize {
        self.channels
    }

    /// Packed scanline at a validated top-down coordinate.
    pub(crate) fn row(&self, y: u32) -> &[u8] {
        let stride = self.frame.width as usize * self.channels;
        let start = (self.frame.height - 1 - y) as usize * stride;
        &self.frame.pixels[start..start + stride]
    }

    pub(crate) fn row_rgb(&self, row: &[u8], offset: usize) -> [u8; 3] {
        let pixel = &row[offset..offset + 3];
        if self.frame.format == PixelFormat::Rgba {
            [pixel[0], pixel[1], pixel[2]]
        } else {
            [pixel[2], pixel[1], pixel[0]]
        }
    }
}

const SIDE: usize = 24;
#[derive(Clone)]
pub struct Patch {
    gray: [f64; SIDE * SIDE],
    mean: f64,
    norm: f64,
}
impl Patch {
    pub fn from_region(view: &FrameView<'_>, rect: Rect) -> Option<Self> {
        if rect.width == 0
            || rect.height == 0
            || rect.x.checked_add(rect.width)? > view.frame.width
            || rect.y.checked_add(rect.height)? > view.frame.height
        {
            return None;
        }
        let mut gray = [0.; SIDE * SIDE];
        let sample = |i: usize, length: u32| {
            ((2 * i + 1) as u64 * u64::from(length) / (2 * SIDE) as u64) as u32
        };
        let offsets: [usize; SIDE] =
            std::array::from_fn(|x| (rect.x + sample(x, rect.width)) as usize * view.channels);
        for (y, line) in gray.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
            let row = view.row(rect.y + sample(y, rect.height));
            for (value, &offset) in line.iter_mut().zip(&offsets) {
                let [r, g, b] = view.row_rgb(row, offset);
                let luma = 77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b);
                *value = f64::from(luma) / 256.;
            }
        }
        let mean = gray.iter().sum::<f64>() / gray.len() as f64;
        let mut squared_norm = 0.;
        for v in &mut gray {
            *v -= mean;
            squared_norm += *v * *v;
        }
        let norm = squared_norm.sqrt();
        Some(Self { gray, mean, norm })
    }
    /// Zero-mean normalized cross-correlation. Flat regions carry no identity.
    pub fn ncc(&self, other: &Self) -> Option<f64> {
        let denominator = self.norm * other.norm;
        (denominator > 1e-8).then(|| {
            (self
                .gray
                .iter()
                .zip(&other.gray)
                .map(|(a, b)| a * b)
                .sum::<f64>()
                / denominator)
                .clamp(-1., 1.)
        })
    }
}

#[derive(Clone)]
pub struct PortraitTemplate {
    pub name: String,
    pub patch: Patch,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub enum Binding {
    Unbound,
    Ambiguous,
    Bound { name: String, confidence: f64 },
}
/// Candidates within the ambiguity margin of a high-confidence match, best first.
pub fn portrait_candidates<'a>(
    patch: &Patch,
    templates: &'a [PortraitTemplate],
) -> Vec<(&'a str, f64)> {
    const MIN_CONFIDENCE: f64 = 0.85;
    const MARGIN: f64 = 0.06;
    // Several appearances of one operator count as one candidate.
    let mut scores = BTreeMap::<&str, f64>::new();
    for template in templates {
        if let Some(score) = patch.ncc(&template.patch)
            && score >= MIN_CONFIDENCE - MARGIN
        {
            let best = scores.entry(&template.name).or_insert(score);
            *best = best.max(score);
        }
    }
    let mut ranked: Vec<_> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    if let Some(&(_, best)) = ranked.first()
        && best >= MIN_CONFIDENCE
    {
        ranked.retain(|(_, score)| best - score < MARGIN);
        ranked
    } else {
        Vec::new()
    }
}
pub fn match_portrait(patch: &Patch, templates: &[PortraitTemplate]) -> Binding {
    match portrait_candidates(patch, templates).as_slice() {
        [] => Binding::Unbound,
        [(name, confidence)] => Binding::Bound {
            name: (*name).into(),
            confidence: *confidence,
        },
        _ => Binding::Ambiguous,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum SlotState {
    Empty,
    Occupied,
    Cooling,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Slot {
    pub index: usize,
    pub rect: Rect,
    pub state: SlotState,
    pub binding: Binding,
}

/// Right-anchored portrait crops, in screen order. Count is the visible squad capacity.
pub fn slot_regions(width: u32, height: u32, ui_scaler: f64, count: usize) -> Vec<Rect> {
    if count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    // The 2560x1440 PC client at minimum HUD scale has card dividers at
    // x=1493, 1707, 1920, 2133, 2347. Round edges, not successive pitches.
    let scale = (f64::from(width) / 2560.).min(f64::from(height) / 1440.)
        * ui_edge_scale(ui_scaler)
        / ui_edge_scale(0.);
    let pitch = (2560. / 12. * scale).max(1.);
    let count = count.min((f64::from(width) / pitch).round() as usize);
    let edge = |from_right: usize| width.saturating_sub((from_right as f64 * pitch).round() as u32);
    let card_height = ((220. * scale).round() as u32).clamp(1, height);
    (0..count)
        .map(|i| Rect {
            x: edge(count - i),
            y: height - card_height,
            width: edge(count - i - 1) - edge(count - i),
            height: card_height,
        })
        .collect()
}
pub fn deployment_slots(
    frame: &CapturedFrame,
    ui_scaler: f64,
    count: usize,
    templates: &[PortraitTemplate],
) -> io::Result<Vec<Slot>> {
    let view = FrameView::new(frame)?;
    Ok(slot_regions(frame.width, frame.height, ui_scaler, count)
        .into_iter()
        .enumerate()
        .map(|(index, rect)| {
            let patch = Patch::from_region(&view, rect).expect("slot fits capture");
            let contrast = patch.norm / SIDE as f64;
            // Empty backgrounds are dark and nearly uniform. The cooldown mask
            // retains portrait texture but darkens most pixels under a bright timer.
            let bright = || {
                patch
                    .gray
                    .iter()
                    .filter(|v| **v + patch.mean > 155.)
                    .count()
            };
            // The exposed map behind a removed card can include a few bright
            // tile edges even though almost the whole rectangle is dark.
            let dark_background = || {
                patch.gray.iter().filter(|v| **v + patch.mean < 55.).count() * 100
                    >= patch.gray.len() * 95
            };
            let state = if patch.mean < 40. && (contrast < 6. || dark_background()) {
                SlotState::Empty
            } else if patch.mean < 65. && contrast >= 12. && bright() >= 3 {
                SlotState::Cooling
            } else if contrast >= 16. && patch.mean >= 50. {
                SlotState::Occupied
            } else {
                SlotState::Unknown
            };
            let binding = match state {
                SlotState::Occupied | SlotState::Cooling => match_portrait(&patch, templates),
                _ => Binding::Unbound,
            };
            Slot {
                index,
                rect,
                state,
                binding,
            }
        })
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAnchor {
    PauseMenu,
    Settlement,
    BattleEnd,
}
/// Match a caller-calibrated anchor within its current physical ROI.
pub fn detect_anchor(
    view: &FrameView<'_>,
    rect: Rect,
    anchor: UiAnchor,
    reference: &Patch,
) -> Option<UiAnchor> {
    Patch::from_region(view, rect)?
        .ncc(reference)
        .filter(|score| *score >= 0.92)
        .map(|_| anchor)
}
