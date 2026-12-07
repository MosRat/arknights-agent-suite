use crate::error::ToolError;
use arknights_observe::intel::{OperatorIntel, StageIntel};
use arknights_plan::{Direction, GridPos};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn rotate_and_clip(
    offsets: &[[i32; 2]],
    origin: GridPos,
    direction: Direction,
    width: i32,
    height: i32,
) -> Vec<GridPos> {
    let mut tiles = BTreeSet::new();
    for &[dx, dy] in offsets {
        let (dx, dy) = (i64::from(dx), i64::from(dy));
        let (a, b) = match direction {
            Direction::Up => (dy, -dx),
            Direction::Down => (-dy, dx),
            Direction::Left => (-dx, -dy),
            Direction::Right | Direction::None => (dx, dy),
        };
        let (col, row) = (i64::from(origin.x) + a, i64::from(origin.y) + b);
        if (0..i64::from(width)).contains(&col) && (0..i64::from(height)).contains(&row) {
            tiles.insert(GridPos {
                x: col as i32,
                y: row as i32,
            });
        }
    }
    tiles.into_iter().collect()
}

pub(crate) fn evaluate(
    stage: &StageIntel,
    op: &OperatorIntel,
    tile: Option<[i32; 2]>,
    direction: Option<&str>,
    skill_index: Option<usize>,
    top_k: usize,
) -> Result<Value, ToolError> {
    let missing = |msg| {
        ToolError::new(
            "IntelNotFound",
            msg,
            "Use a terrain-enabled intel pack or full gamedata.",
        )
    };
    let terrain = stage
        .terrain
        .as_ref()
        .ok_or_else(|| missing("stage terrain unavailable"))?;
    let skill_range = if let Some(i) = skill_index {
        op.skills
            .iter()
            .find(|s| s.index == i)
            .ok_or_else(|| ToolError::invalid(format!("skill {i} unavailable for {}", op.name)))?
            .range_right
            .as_ref()
    } else {
        None
    };
    let offsets = skill_range
        .or(op.attack_range_right.as_ref())
        .ok_or_else(|| missing("operator range unavailable"))?;
    let mut buildable = BTreeSet::new();
    let position = op
        .position
        .as_deref()
        .ok_or_else(|| missing("operator position unavailable"))?;
    if matches!(position, "MELEE" | "ALL") {
        buildable.extend(terrain.ground_buildable.iter().copied());
    }
    if matches!(position, "RANGED" | "ALL") {
        buildable.extend(terrain.high_buildable.iter().copied());
    }
    let occupied: BTreeSet<_> = stage
        .predefines
        .iter()
        .filter(|p| !p.hidden)
        .filter_map(|p| p.tile)
        .collect();
    let hidden_predefines: BTreeSet<_> = stage
        .predefines
        .iter()
        .filter(|p| p.hidden)
        .filter_map(|p| p.tile)
        .collect();
    let active: BTreeSet<_> = stage
        .waves
        .iter()
        .flatten()
        .flat_map(|w| {
            w.spawns
                .iter()
                .filter_map(|s| usize::try_from(s.route_index).ok())
        })
        .collect();
    let mut waypoints: BTreeMap<[i32; 2], Vec<usize>> = BTreeMap::new();
    for r in stage
        .routes
        .iter()
        .flatten()
        .filter(|r| active.contains(&r.route_index))
    {
        let moves = r
            .checkpoints
            .iter()
            .filter(|c| matches!(c.kind.as_str(), "move" | "patrol_move" | "appear_at_pos"))
            .filter_map(|c| c.tile);
        for pos in r.start.into_iter().chain(moves).chain(r.end) {
            waypoints.entry(pos).or_default().push(r.route_index);
        }
    }
    let width = stage.width.unwrap_or_default();
    let height = stage.height.unwrap_or_default();
    let coverage = |[x, y]: [i32; 2], facing: &str| {
        let mut tiles = BTreeSet::new();
        let mut hits = BTreeSet::new();
        for &[dx, dy] in offsets {
            let (dx, dy) = (i64::from(dx), i64::from(dy));
            let (a, b) = match facing {
                "Up" => (dy, -dx),
                "Down" => (-dy, dx),
                "Left" => (-dx, -dy),
                _ => (dx, dy),
            };
            let (col, row) = (i64::from(x) + a, i64::from(y) + b);
            if (0..i64::from(width)).contains(&col) && (0..i64::from(height)).contains(&row) {
                let pos = [col as i32, row as i32];
                tiles.insert(pos);
                if let Some(routes) = waypoints.get(&pos) {
                    hits.extend(routes.iter().copied());
                }
            }
        }
        (tiles, hits)
    };
    let mut result = json!({"stage_id":stage.stage_id,"operator":op.id,"total_active_routes":active.len(),
        "note":"Explicit waypoint hits are lower bounds. Dynamic boxes and pathfinding can change intermediate tiles."});
    if let Some((pos, facing)) = tile.zip(direction) {
        if !matches!(facing, "Up" | "Down" | "Left" | "Right") {
            return Err(ToolError::invalid(
                "direction must be one of Up, Down, Left, Right",
            ));
        }
        let in_bounds = (0..width).contains(&pos[0]) && (0..height).contains(&pos[1]);
        let (covered, hits) = coverage(pos, facing);
        result["tile"] = json!(pos);
        result["direction"] = json!(facing);
        result["covered_tiles"] = json!(covered);
        result["covered_routes"] = json!(hits);
        result["explicit_route_hits"] = json!(hits.len());
        let matches_position = buildable.contains(&pos);
        let has_predefine_overlap = occupied.contains(&pos);
        let has_hidden_predefine_overlap = hidden_predefines.contains(&pos);
        result["tile_legality"] = json!({
            "in_bounds": in_bounds,
            "matches_position": matches_position,
            "has_predefine_overlap": has_predefine_overlap,
            "has_hidden_predefine_overlap": has_hidden_predefine_overlap,
            "legal": in_bounds && matches_position && !has_predefine_overlap
        });
    } else {
        let mut ranked = Vec::new();
        for &pos in buildable.difference(&occupied) {
            for facing in ["Up", "Down", "Left", "Right"] {
                let (_, hits) = coverage(pos, facing);
                ranked.push((std::cmp::Reverse(hits.len()), pos, facing));
            }
        }
        ranked.sort_unstable();
        result["placements"] = Value::Array(
            ranked
                .into_iter()
                .take(top_k)
                .map(|(hits, pos, facing)| {
                    let mut entry = json!({
                        "tile": pos,
                        "direction": facing,
                        "explicit_route_hits": hits.0,
                        "has_predefine_overlap": false
                    });
                    if hidden_predefines.contains(&pos) {
                        entry["has_hidden_predefine_overlap"] = json!(true);
                    }
                    entry
                })
                .collect(),
        );
    }
    Ok(result)
}
