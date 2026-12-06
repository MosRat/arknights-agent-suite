//! Map XY is centered on the board, with the front faces of elevated tiles at negative Z.
//! Pixels use a top-left origin in the physical client area.
use crate::data::StageData;
use arknights_plan::GridPos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Normal,
    DeploySide,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pixel {
    pub x: f64,
    pub y: f64,
}

pub struct Projection<'a> {
    stage: &'a StageData,
    width: u32,
    height: u32,
    matrix: [[f64; 4]; 4],
}
impl<'a> Projection<'a> {
    pub fn new(stage: &'a StageData, width: u32, height: u32, mode: ViewMode) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let (eye, yaw) = match mode {
            ViewMode::Normal => (stage.view[0], 0.0_f64),
            ViewMode::DeploySide => (stage.view[1], -10.0_f64),
        };
        let (s, c) = 30.0_f64.to_radians().sin_cos();
        let (sy, cy) = yaw.to_radians().sin_cos();
        // Orthonormal camera axes in world space. The dot product with
        // (world - eye) gives camera-space x, y and forward depth.
        let right = [cy, 0., -sy];
        let up = [-s * sy, c, -s * cy];
        let forward = [c * sy, s, c * cy];
        let row = |axis: [f64; 3], scale: f64| {
            let offset = -axis.iter().zip(eye).map(|(a, b)| a * b).sum::<f64>();
            [
                axis[0] * scale,
                axis[1] * scale,
                axis[2] * scale,
                offset * scale,
            ]
        };
        let focal = 1. / 20.0_f64.to_radians().tan(); // half vertical field of view
        let mut depth = row(forward, 1.);
        // Standard perspective near/far mapping into [0,1] after the divide.
        let (near, far) = (0.1, 1000.);
        for element in &mut depth {
            *element *= far / (far - near);
        }
        depth[3] -= near * far / (far - near);
        let matrix = [
            row(right, focal * f64::from(height) / f64::from(width)),
            row(up, focal),
            depth,
            row(forward, 1.),
        ];
        Some(Self {
            stage,
            width,
            height,
            matrix,
        })
    }
    fn project(&self, pos: GridPos, dx: f64, dy: f64) -> Option<Pixel> {
        let z = -0.4 * f64::from(*self.stage.heights.get(&pos)?);
        let world = [
            f64::from(pos.x) + dx + (1. - f64::from(self.stage.map.width)) / 2.,
            (f64::from(self.stage.map.height) - 1.) / 2. - f64::from(pos.y) - dy,
            z,
            1.,
        ];
        let [x, y, depth, w] = self
            .matrix
            .map(|row| row.iter().zip(world).map(|(a, b)| a * b).sum::<f64>());
        if !(w > 0. && (0.0..=w).contains(&depth)) {
            return None;
        }
        Some(Pixel {
            x: (1. + x / w) * f64::from(self.width) * 0.5,
            y: (1. - y / w) * f64::from(self.height) * 0.5,
        })
    }
    pub fn tile_center(&self, pos: GridPos) -> Option<Pixel> {
        self.project(pos, 0., 0.)
    }
    pub fn tile_corners(&self, pos: GridPos) -> Option<[Pixel; 4]> {
        Some([
            self.project(pos, -0.5, -0.5)?,
            self.project(pos, 0.5, -0.5)?,
            self.project(pos, 0.5, 0.5)?,
            self.project(pos, -0.5, 0.5)?,
        ])
    }
    pub fn pixel_to_nearest_tile(&self, p: Pixel) -> Option<GridPos> {
        if !(0.0..self.width.into()).contains(&p.x) || !(0.0..self.height.into()).contains(&p.y) {
            return None;
        }
        self.stage
            .map
            .tiles
            .keys()
            .filter_map(|&tile| {
                let center = self.tile_center(tile)?;
                Some((tile, (center.x - p.x).hypot(center.y - p.y)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(tile, _)| tile)
    }
}
