---
name: arknights-mcp
description: "Operate the Windows PC client of Arknights through arknights-mcp: query offline stage/operator/enemy intelligence and route coverage, manage player squad profiles, navigate menus, inspect annotated screenshots with range overlays, execute frame-exact 1x-paused tactical actions, and export/replay zero-drift plans."
---

# Arknights MCP Operational Skill

Use this skill whenever an agent interacts with *Arknights* via the `arknights-mcp` server (28 tools, 4 resources).

---

## 1. Standard Low-Token Workflow

### Phase A — Offline Planning (No Attachment Needed, Read-Only Safe)
1. **Resolve IDs**: Call `intel_search` to map display codes or names (e.g., `7-18` → `main_07-16`).
2. **Stage Summary First**: Call `intel_stage({"stage_id": "...", "detail": "summary"})` instead of full mode to save up to ~90% context on long stages.
3. **On-Demand Drill-Down**:
   - Inspect one wave without repeating enemy tables: `intel_stage({"stage_id": "...", "wave_index": 0, "include_enemies": false, "include_routes": false})`.
   - Inspect one route: `intel_stage({"stage_id": "...", "route_index": 0, "include_waves": false, "include_enemies": false})`.
   - Inspect terrain (including `ground_passable_only` tiles): pass `"include_terrain": true`.
   - Note: `count` is guaranteed spawns; `conditional_count` is random-group alternatives.
4. **Operator & Coverage**:
   - Check saved roster/squads with `squad_profile_get({})`.
   - Query `intel_operator` (pass `use_profile: true` or explicit `elite`/`level`/`skill_level`). Check `duration_kind` (`timed`/`instant`/`infinite`/`passive`) together with the description.
   - Rank or verify placements with `intel_coverage` (supports optional `skill_index: 1..3`; rejects locked skills for the evaluated elite/level).

### Phase B — Menu Navigation & Stage Entry
1. Call `session_attach({})` from lobby/menu (unscoped) or `session_attach({"stage_id": "..."})` in battle.
2. Call `observe_screen({"overlay": "ui_grid"})` on unscoped screens to read normalized `[0..1, 0..1]` coordinates, then `ui_click({"point": [x, y], "expected_rev": rev})`.
3. Load the stage metadata with `session_set_stage({"stage_id": "..."})`, then enter battle with `stage_enter({"expected_rev": rev})` (resets clock and pauses at `1x_paused` by default).
4. **Bind Squad Slots After Entry**: Stage entry clears the roster. Use `squad_bind_batch({"squad_name": "...", "expected_rev": rev})` or explicit `bindings: [{"slot_index": 0, "operator_name": "..."}]` to bind all slots in one revision.

### Phase C — Frame-Exact Battle Loop
1. **Confirm 1× Pause**: Call `observe_state({"detail": "compact"})` and check `summary.can_step_frames == true` (`1x_paused`, cursor unobstructed).
   - If running, call `battle_set_paused({"paused": true, "expected_rev": rev})`.
   - If `2x_paused`, call `battle_toggle_speed({"expected_rev": rev})` to reach `1x_paused`.
2. **Poll Cheaply**: Pass `since_rev: last_rev` to `observe_state` to get `{unchanged: true}` when semantic state has not changed.
3. **Preview Before Deploying**: Use `observe_screen({"show_ranges": true, "preview_deploy": {"operator_name": "...", "tile": [x, y], "direction": "Right"}})` to verify projected footprint and facing arrow on the live frame.
4. **Step & Act**:
   - Advance via `battle_advance` (`to_frame` or `delta_frames`) — strictly requires `1x_paused`.
   - Execute `battle_deploy`, `battle_skill`, or `battle_retreat`, chaining every receipt's `state_rev` into the next `expected_rev`.
5. **Export Before Restarting**: Call `trace_export_plan` **before** `stage_restart` or `stage_enter`, as a new battle clears previous trace entries and field roster. Validate with `plan_validate`, then replay with `plan_replay`.

---

## 2. Critical Rules & Gotchas

- **Coordinate Systems**:
  - Logical map tiles `[x, y]` use **top-left origin** (`x` right, `y` down), matching `stage_map_info`, `intel_stage`, `intel_coverage`, and `battle_*`.
  - `ui_click` defaults to `coords: "normalized"` (`[0..1, 0..1]`). `coords: "pixels"` uses **physical client-area pixels**, which differ from resized `observe_screen` PNG coordinates when `max_width` downscales the image.
- **Zero-Based vs One-Based Indices**:
  - Deployment bar `slot_index`, `wave_index`, and `route_index` are **0-based**.
  - Intel `skill_index` is **1-based** (`1..3`).
- **`frame_id` vs `elapsed_frames`**:
  - `frame_id` is the monotonic capture counter; `elapsed_frames` is the logical 30fps battle clock. Always use `elapsed_frames` for tactical timing.
- **Roster Tracking Limits**:
  - `deployed` / `deployed_details` tracks session actions and replay-prefix reconstruction. Operator deaths or manual human input outside MCP can make it stale — always verify visually via `observe_screen` when uncertain.
- **Read-Only & Dry-Run Semantics**:
  - `--read-only` allows `intel_*`, `squad_profile_get`, `observe_state`, `observe_screen` (without `save_path`), `trace_export_plan` (without `output_path`), `plan_validate`, `plan_replay` (with `dry_run: true`), `session_attach`, `session_set_stage`, `session_status`, and `session_abort`.
  - Ordinary battle writes (`battle_*`, `squad_bind_*`, `ui_click`, `stage_enter`, `stage_restart`, `squad_profile_update`) are **rejected in `--read-only` mode even with `dry_run: true`**.
  - On `dry_run: true`, `ActionReceipt.confirmed_frame` is the **starting** frame, and `battle_advance` previews only the next deterministic pulse because subsequent pulses depend on live capture confirmation.

---

## 3. Error Recovery Playbook

| Error Code | Recovery Action |
| --- | --- |
| `StaleState` | Read `current_rev` and `current_frame` from the error JSON, call `observe_state` / `observe_screen`, verify the board still matches your intent, then resubmit with the latest `state_rev`. Never blindly retry with the new rev without checking state. |
| `NotAttached` | Call `session_attach` first. |
| `NoStageLoaded` | Call `session_set_stage({"stage_id": "..."})` before tile actions or `show_ranges` / `preview_deploy`. |
| `PreBarrierFailed` | Check `actual` state (e.g., `2x_paused` or running or `cursor_blocked`), pause/toggle speed to `1x_paused`, and ensure the cursor is not hovering over the cost bar. |
| `Timeout` / Foreground Lost | Ensure the game window is foreground and unobstructed with matching elevation (Admin/Medium RID), inspect `observe_screen`, and check `session_status` before retrying. |
| `IntelNotFound` | Use `intel_search` to confirm exact ID, or run `arknights-mcp sync-intel` / configure `--gamedata-dir`. |
| `ReplayFailed` / `Aborted` | Inspect `report.failure_context` and `observe_screen`. After `session_abort`, re-attach via `session_attach` before resuming control. |
