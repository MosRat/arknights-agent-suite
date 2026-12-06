use arknights_observe::{
    analysis::scanner::{BattleState, PixelFormat},
    capture::CapturedFrame,
    clock::{ClockSample, Observation},
    data::{ExternalMaaResourceProvider, ResourceProvider, StageData},
    overlay::annotated_png,
    projection::{Projection, ViewMode},
    vision::*,
};
use arknights_plan::{GridPos, StageMap, TileKind};
use serde_json::json;
use std::{
    fs,
    io::{self, Cursor},
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn external_resources_are_loaded_independently_and_cached() {
    let root = std::env::temp_dir().join(format!(
        "arknights-resource-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let dir = root.join("Arknights-Tile-Pos");
    fs::create_dir_all(&dir).unwrap();
    let mut provider = ExternalMaaResourceProvider::new(&root);
    let error = provider.stage_index().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(error.to_string().contains("ARKNIGHTS_DATA_DIR"));
    let index = json!({
        "stage-level":{"stageId":"stage","filename":"test.json","code":"T-1","name":"shared"},
        "main_01-07":{"stageId":"main_01-07","filename":"test.json","code":"1-7","name":"shared"},
        "main_01-07#f#":{"stageId":"main_01-07#f#","filename":"variant.json","code":"1-7"},
        "other":{"stageId":"other","filename":"other.json","name":"shared","code":"stage"},
        "alias":{"stageId":"alias","filename":"test.json","code":"T-1"}
    });
    fs::write(dir.join("overview.json"), index.to_string()).unwrap();
    let cell =
        |key, build, height| json!({"tileKey":key,"heightType":height,"buildableType":build});
    let mut level = json!({"view":[[0,-5,-8],[1,-5,-9]],"width":3,"height":2,"tiles":[
        [cell("tile_road",1,0),cell("tile_wall",2,1),cell("tile_floor",0,0)],
        [cell("tile_start",0,0),cell("tile_end",0,0),cell("tile_device",0,0)]]});
    level["width"] = 4.into();
    fs::write(dir.join("test.json"), level.to_string()).unwrap();
    assert_eq!(
        provider.stage("stage").err().unwrap().kind(),
        io::ErrorKind::InvalidData
    );
    level["width"] = 3.into();
    fs::write(dir.join("test.json"), level.to_string()).unwrap();
    let stage = provider.stage("T-1").unwrap();
    assert_eq!(stage.map.tile_at([1, 0].into()), Some(TileKind::High));
    assert_eq!(stage.map.tile_at([1, 1].into()), Some(TileKind::DoorBlue));
    assert_eq!(stage.view[1], [1., -5., -9.]);
    assert_eq!(provider.stage("1-7").unwrap().map.width, 3);
    assert_eq!(provider.stage("stage").unwrap().map.width, 3);
    assert!(
        provider
            .stage("shared")
            .err()
            .unwrap()
            .to_string()
            .contains("ambiguous")
    );
    assert!(
        provider
            .stage("missing")
            .err()
            .unwrap()
            .to_string()
            .contains("missing")
    );
    fs::write(
        root.join("battle_data.json"),
        r#"{"chars":{"char_test":{"name":"Test","profession":"MEDIC"}}}"#,
    )
    .unwrap();
    assert_eq!(provider.operators().unwrap()["char_test"].name, "Test");
    for path in [
        dir.join("test.json"),
        dir.join("overview.json"),
        root.join("battle_data.json"),
    ] {
        fs::remove_file(path).unwrap();
    }
    assert_eq!(provider.stage("stage-level").unwrap().map.width, 3);
    assert_eq!(provider.operators().unwrap().len(), 1);
    fs::remove_dir(dir).unwrap();
    fs::remove_dir(root).unwrap();
}

fn board() -> StageData {
    let cells = (0..3)
        .flat_map(|y| {
            (0..3).map(move |x| {
                (
                    GridPos { x, y },
                    if x == 0 {
                        TileKind::DoorRed
                    } else {
                        TileKind::DoorBlue
                    },
                )
            })
        })
        .collect();
    let map = StageMap {
        width: 3,
        height: 3,
        tiles: cells,
    };
    let heights = map.tiles.keys().map(|&p| (p, 0)).collect();
    StageData {
        map,
        heights,
        view: [[0., -5., -75.0_f64.sqrt()], [1., -5.5, -9.]],
    }
}
#[test]
fn physical_projections_at_four_sizes() {
    let stage = board();
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440)] {
        let normal = Projection::new(&stage, w, h, ViewMode::Normal).unwrap();
        // Eye is ten world units away, looking directly at the middle tile.
        let center = normal.tile_center([1, 1].into()).unwrap();
        assert!(
            (center.x - f64::from(w) / 2.).abs() < 1e-8
                && (center.y - f64::from(h) / 2.).abs() < 1e-8
        );
        let right = normal.tile_center([2, 1].into()).unwrap();
        assert!(
            (right.x - center.x - f64::from(h) / (20. * 20_f64.to_radians().tan())).abs() < 1e-8
        );
        let side = Projection::new(&stage, w, h, ViewMode::DeploySide).unwrap();
        assert!((side.tile_center([1, 1].into()).unwrap().x - center.x).abs() > 2.);
        for view in [normal, side] {
            for &p in stage.map.tiles.keys() {
                let pixel = view.tile_center(p).unwrap();
                assert_eq!(view.pixel_to_nearest_tile(pixel), Some(p));
                let corners = view.tile_corners(p).unwrap();
                assert!(corners[0].x < corners[1].x && corners[0].y < corners[3].y);
            }
        }
    }
}

fn frame(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> CapturedFrame {
    let mut bytes = Vec::new();
    for y in (0..height).rev() {
        for x in 0..width {
            let [r, g, b] = pixel(x, y);
            bytes.extend([b, g, r, 255]);
        }
    }
    CapturedFrame {
        width,
        height,
        format: PixelFormat::Bgra,
        pixels: bytes.into(),
    }
}
#[test]
fn slot_states_template_confidence_and_anchors() {
    let (w, h) = (640, 360);
    let regions = slot_regions(w, h, 1., 3);
    assert_ne!(regions, slot_regions(w, h, 0., 3));
    let f = frame(w, h, |x, y| {
        let Some(slot) = regions
            .iter()
            .position(|r| x >= r.x && x < r.x + r.width && y >= r.y)
        else {
            return [0; 3];
        };
        match slot {
            0 => [0; 3],
            1 => {
                if (x / 4 + y / 5) % 2 == 0 {
                    [180; 3]
                } else {
                    [60; 3]
                }
            }
            _ => {
                if x % 23 < 2 {
                    [240; 3]
                } else {
                    [18; 3]
                }
            }
        }
    });
    let view = FrameView::new(&f).unwrap();
    let patch = Patch::from_region(&view, regions[1]).unwrap();
    let templates = ["A", "B"].map(|name| PortraitTemplate {
        name: name.into(),
        patch: patch.clone(),
    });
    let slots = deployment_slots(&f, 1., 3, &templates[..1]).unwrap();
    assert_eq!(slots[0].state, SlotState::Empty);
    assert_eq!(slots[1].state, SlotState::Occupied);
    assert_eq!(slots[2].state, SlotState::Cooling);
    assert!(matches!(&slots[1].binding,Binding::Bound{name,..} if name=="A"));
    assert_eq!(match_portrait(&patch, &templates), Binding::Ambiguous);
    for i in [0, 2] {
        assert_eq!(
            match_portrait(&Patch::from_region(&view, regions[i]).unwrap(), &templates),
            Binding::Unbound
        );
    }
    assert_eq!(
        detect_anchor(&view, regions[1], UiAnchor::PauseMenu, &patch),
        Some(UiAnchor::PauseMenu)
    );
    assert_eq!(
        detect_anchor(&view, regions[0], UiAnchor::PauseMenu, &patch),
        None
    );
}

#[test]
fn nearest_neighbor_keeps_channel_order_and_bottom_up_rows_at_odd_sizes() {
    use arknights_observe::overlay::{OverlayMode, render_screen};
    for format in [PixelFormat::Bgr, PixelFormat::Bgra, PixelFormat::Rgba] {
        let mut pixels = Vec::new();
        for y in (0..5).rev() {
            for x in 0..7 {
                match format {
                    PixelFormat::Bgr => pixels.extend([91, y, x]),
                    PixelFormat::Bgra => pixels.extend([91, y, x, 17]),
                    PixelFormat::Rgba => pixels.extend([x, y, 91, 17]),
                }
            }
        }
        let mut obs = screen_sample();
        obs.frame = CapturedFrame {
            width: 7,
            height: 5,
            format,
            pixels: pixels.into(),
        };
        for (width, height) in [(1, 1), (4, 3), (7, 5)] {
            let bytes = render_screen(
                &obs,
                None,
                ViewMode::Normal,
                &[],
                Some(width),
                OverlayMode::None,
            )
            .unwrap();
            let mut decoder = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
            let mut rgb = vec![0; decoder.output_buffer_size().unwrap()];
            let info = decoder.next_frame(&mut rgb).unwrap();
            assert_eq!((info.width, info.height), (width, height));
            let expected: Vec<_> = (0..height)
                .flat_map(|y| {
                    (0..width)
                        .flat_map(move |x| [(x * 7 / width) as u8, (y * 5 / height) as u8, 91])
                })
                .collect();
            assert_eq!(rgb, expected);
        }
    }
}

#[test]
fn resized_png_has_top_down_rgb_grid_doors_and_slot_status() {
    let o = screen_sample();
    let slots = deployment_slots(&o.frame, 1., 1, &[]).unwrap();
    let bytes = annotated_png(&o, Some(&board()), ViewMode::Normal, &slots, Some(160)).unwrap();
    let mut decoder = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
    let mut rgb = vec![0; decoder.output_buffer_size().unwrap()];
    let info = decoder.next_frame(&mut rgb).unwrap();
    assert_eq!((info.width, info.height), (160, 90));
    assert_eq!(&rgb[..3], &[15, 20, 200]);
    assert_eq!(&rgb[89 * 160 * 3..89 * 160 * 3 + 3], &[200, 20, 15]);
    for color in [[255, 68, 64], [58, 151, 255], [255, 220, 100], [255; 3]] {
        assert!(
            rgb.as_chunks::<3>().0.contains(&color),
            "missing annotation {color:?}"
        );
    }
}
#[test]
fn exposed_dark_map_with_sparse_bright_edges_is_an_empty_slot() {
    let f = frame(
        640,
        360,
        |x, y| if (x + y) % 43 == 0 { [170; 3] } else { [29; 3] },
    );
    assert_eq!(
        deployment_slots(&f, 0., 1, &[]).unwrap()[0].state,
        SlotState::Empty
    );
}

#[test]
fn five_cards_match_physical_client_dividers_at_minimum_hud_scale() {
    let slots = slot_regions(2560, 1440, 0., 5);
    for (s, x) in slots.iter().zip([1493, 1707, 1920, 2133, 2347]) {
        assert_eq!((s.x, s.y), (x, 1220));
    }
    assert_eq!(slots.len(), 5);
    assert_eq!(slots[4].x + slots[4].width, 2560);
}

fn screen_sample() -> Observation {
    let f = frame(
        320,
        180,
        |_, y| if y < 90 { [15, 20, 200] } else { [200, 20, 15] },
    );
    Observation {
        frame: f,
        sample: ClockSample {
            frame_id: 2,
            elapsed_frames: 31,
            cycle_frame: None,
            total_frames_in_cycle: 30,
            battle_state: BattleState::OneXPaused,
            cost_is_negative: false,
            cursor_blocked: false,
            capture_timestamp_ns: 0,
            capture_duration_us: 0,
            timing_debug: None,
        },
    }
}

#[test]
fn unscoped_ui_grid_scales_lines_ticks_and_status() {
    use arknights_observe::overlay::{OverlayMode, render_screen};
    let o = screen_sample();
    let render =
        |overlay| render_screen(&o, None, ViewMode::Normal, &[], Some(160), overlay).unwrap();
    let grid = render(OverlayMode::UiGrid);
    assert_eq!(grid, render(OverlayMode::TileGrid));
    assert_eq!(grid, render(OverlayMode::Full));
    assert_ne!(grid, render(OverlayMode::None));
    let mut reader = png::Decoder::new(Cursor::new(grid)).read_info().unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    assert_eq!((info.width, info.height), (160, 90));
    let pixel = |x: usize, y: usize| &rgb[3 * (160 * y + x)..3 * (160 * y + x) + 3];
    for i in 1..10 {
        let x = (159. * f64::from(i) / 10.).round() as usize;
        let y = (89. * f64::from(i) / 10.).round() as usize;
        assert_eq!(pixel(x, 75), [166, 196, 205]);
        assert_eq!(pixel(159, y), [166, 196, 205]);
        assert_eq!(pixel(x, 9), [255; 3]);
        assert_eq!(pixel(2, y), [255; 3]);
    }
    assert_eq!(pixel(2, 2), [255; 3]);
}
