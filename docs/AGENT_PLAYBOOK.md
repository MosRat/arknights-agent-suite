# Agent playbook

## Plan with a small context

1. Resolve display codes and names with `intel_search`. For example, searching stages for `7-18` returns the regular stage ID `main_07-16`.
2. Call `intel_stage({"stage_id":"main_07-16","detail":"summary"})`. Use the opening DP, wave times and enemy counts to select a wave of interest. Read each enemy’s stats in the order given by `enemy_stat_fields`. Absent mechanic tags mean no recognized tag. For a boss, use `intel_enemy` to inspect abilities and phase parameters.
3. Call `intel_coverage({"stage_id":"main_07-16","operator":"SilverAsh","top_k":3})`. Compare a placement with and without `skill_index:3`, supplying the same `tile` and `direction` on both calls. Coordinates start at the upper left. Recommendations exclude predefined positions. To inspect the underlying groups, request `include_terrain:true` on the stage. A route hit counts an explicit waypoint inside the footprint. Intermediate movement, dynamic boxes and target selection require observation.
4. Fetch a wave with `intel_stage({"stage_id":"main_07-16","wave_index":0,"include_enemies":false,"include_routes":false})`. For a referenced route, pass its `route_index` with `include_waves:false` and `include_enemies:false`. Wave and route indices start at zero. A summary wave begins after its pre-delay and ends when its last scheduled fragment finishes, before the post-delay. Nominal times include scripted delays. Clear gates can postpone later waves.
5. Call `intel_operator` with the actual `elite`, `level` and `skill_level`. Check deployment cost and initial SP. Use `duration_kind` and the description together for passives, instant attacks, timed windows and stance changes.

## Execute and record a battle

1. Use `session_attach` with the stage ID. Supply an independently known `current_frame` for a mid-battle attachment. Call `observe_screen` and check the logical frame, battle speed, DP, deployment bar and occupied tiles.
2. Pass the latest `state_rev` as `expected_rev` to `battle_set_paused` with `paused:true`. Confirm a trusted 1× pause. If paused at 2×, call `battle_toggle_speed` and check its receipt.
3. Use `battle_advance` with one of `to_frame` or `delta_frames`. Check the confirmed frame and observe the board at each decision. A spawn time estimates when an enemy appears. Watch for its arrival at the choke, skill readiness and boss phase transitions.
4. Call `battle_deploy` with a slot index or bound operator name, tile and facing. Call `battle_skill` or `battle_retreat` with a tile or bound name. Chain each receipt’s `state_rev` into the next action’s `expected_rev`. On `StaleState`, read `current_rev` and `current_frame`, observe again, and re-evaluate whether the action still applies before resubmitting.
5. After the run, call `trace_export_plan` and inspect the confirmed actions and lint result. Restore the matching stage, squad, speed and starting frame before `plan_replay`. Supply the exported plan via `plan_json` or `plan_path` and check the per-action replay report.
