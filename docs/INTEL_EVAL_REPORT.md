# Intel evaluation · 7 December 2026

**17/25 for agent guidance.** The tools support a costed opening for 1-7 and identify tiles shared by every active route. On 7-18 they identify Patriot's route, waits and revive parameters, but cannot predict his arrival frame or confirm that a burst will kill him. All four plans below were offline exercises using MCP responses. No live clear was attempted.

## Upstream and cache

Built the Windows release binary and sparse-checked out the CN Excel and levels trees at `a4a8be6de10f69f96490c0d3e7282759b8b0941c` (3 December). The released MIT stage pack installed into the default map cache with 940 maps and 252,813 compressed bytes. The first intel build stopped on a null stage code. After correcting the reader, both builds below completed against the original checkout. [GameData revision](https://github.com/Kengxxiao/ArknightsGameData/tree/a4a8be6de10f69f96490c0d3e7282759b8b0941c) · [Stage-data release](https://github.com/MosRat/arknights-agent-suite/releases/tag/stage-data)

| Intel pack | Stage IDs | Unique levels | Operators | Enemies¹ | Gzip bytes | JSON bytes | Packing time |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Guide's six prefixes | 2,923 | 2,024 | 441 | 2,254 | 2,239,866 | 44,217,116 | 0.943 s |
| Revised weekly defaults, installed | 3,093 | 2,194 | 441 | 2,254 | 2,422,444 | 47,025,610 | 1.047 s |

¹ Manifest count, the larger of the enemy database and handbook counts. Final pack SHA-256 was `2325a6e0274c6bd7ee192944567d439a8a06a461ddb4c20e135dbdea7cca2c6c`. For each build, repeating `sync-intel --from-file` with the manifest digest preserved both files' hashes and modification times. An all-zero digest exited 1 and preserved the installed files. Downloaded data and RPC captures stayed outside the checkout.

## Real-data verification

Initialized the release server over read-only stdio with both data-directory environment overrides removed. The primary run used the default caches. For every row below, stage intel was full, dimensions agreed with the available map, spawn-group totals matched every listed enemy count, and all predefined instances matched upstream coordinates and were in bounds. An **active** route is one referenced by a spawn group. All route endpoints, including unused entries, matched the source conversion `[col, height - 1 - row]`.

| Stage | Grid | Active / listed routes | Enemies / predefined instances | Door and terrain result |
| --- | --- | ---: | ---: | --- |
| 1-7 | 11×7 | 24/27 | 41/1 | Pass for all active routes. One unused route starts and ends on forbidden terrain. |
| 4-4 | 13×9 | 26/26 | 63/0 | Pass for all four entrances and two exits. Stage HP overrides are 2,200 for the soldier and 23,000 for Crownslayer. |
| 7-18 | 12×8 | 33/38 | 45/1 | All 33 end at blue. Only 20 start at red. Nine start on ground and four on tiles classified as forbidden for deployment. These are scripted interior spawns. Search resolves the stage code to `main_07-16`. The guide's literal `main_07-18` failed on both tools. |
| TL-EX-1 | 11×7 | 40/40 | 95/21 | **Default map lookup failed.** Search found `act55side_ex01` and intel loaded. A second read-only server with a temporary MAA map directory confirmed all 40 red-to-blue routes. |
| SN-EX-8 | 12×8 | 43/43 | 58/3 | Independent EX control using the released map. All 43 routes passed. |
| Chernobog, `camp_01` | 11×8 | 177/189 | 400/0 | All 170 walking and seven flying spawn routes passed. The 12 unused routes have placeholder endpoints. |

The supplemental TL-EX-1 check used the overview and regular level file from MaaResource at `5266841355065f0d8fe6b3462ed00689619bf36e`. It exercised `stage_map_info` without changing the default map cache. [Pinned MAA map directory](https://github.com/MaaAssistantArknights/MaaResource/tree/5266841355065f0d8fe6b3462ed00689619bf36e/resource/Arknights-Tile-Pos)

| Operator, enemy or search check | Result |
| --- | --- |
| Myrtle by 桃金娘, Myrtle and character ID | Pass. E2/70 gives 1,565 HP, 520 ATK, 300 DEF and cost 10. S1 has 13/22 SP, 8 s and 14 DP. E1/32/skill 5 gives 1,028 HP, 386 ATK, 226 DEF and 9/27 SP. |
| SilverAsh, Blaze, Thorns, Mountain, Ling, Ethan, Nightingale | Pass for lookups and base-stat interpolation. SilverAsh has eight base offsets and 16 on S3. Blaze S2 returns auto, 70 SP and duration −1. Ethan S1 returns passive, 0 SP and duration 0. Thorns S3 returns 30 s with permanent duration on subsequent use explained in its description. |
| Trait, talent and skill rendering | Pass at default settings for all 441 retained operators. The final scan found zero unresolved brace tokens or remaining opening `<@` / `<$` tags. Utage's heal resolves to 30 at E0 and 70 at E2. Pudding's bounce count changes from three to four. Heavyrain's S1 duration resolves to 4 s. |
| Normal, elite and boss stat levels | Pass. Hound HP rises from 820 to 2,350 at level 1. Duck Lord HP is 18,000/35,000/45,000 at levels 0/1/2, with 100 ATK throughout, silence immunity and an unblockable ability. Patriot retains 500 base DEF at level 1 while HP rises from 45,000 to 60,000. Hound and Patriot now report their unavailable level 2. |
| Movement, attack and mechanics | Pass with phase limits. A drone reports flying and no attack. The AoE caster reports ranged, radius 2.2 and splash in its ability text. Patriot reports melee and silence immunity at base, while the handbook describes his later ranged spear and additional immunities. |
| Search and filters | Pass. Stage searches for `1-7`, `7-18` and `JT8-3` ranked the regular IDs first. `act55side_ex` discovered the recent EX stages. Myrtle/桃金娘 and 爱国者 returned hits in their requested kinds only. All-kind 银灰 also found the alternate operator. |

## Latency, memory and context

Measured wall time from writing a JSON-RPC request through receiving its full response line. Cold means the first intel call after initialization in a new process with the pack already on disk. It includes decode and reply, and does not measure an empty OS disk cache. Warm is the median of 15 repetitions of the same 1-7 request. Windows process memory was sampled immediately before and after the cold reply.

| Build | Cold | Warm median (range) | Working set, MiB | Private bytes, MiB |
| --- | ---: | ---: | ---: | ---: |
| Six-prefix baseline | 186.55 ms | 0.215 ms (0.185–0.253) | 8.22 → 70.36 | 5.56 → 78.88 |
| Final | 203.77 ms | 0.227 ms (0.183–0.287) | 8.21 → 74.36 | 5.56 → 83.52 |

| Final response | Tool text, UTF-8 bytes | JSON-RPC bytes¹ | Approx. tokens² |
| --- | ---: | ---: | ---: |
| 1-7 full | 11,501 | 13,336 | 2,875 |
| 7-18 full | 18,113 | 20,765 | 4,528 |
| Chernobog full | 58,637 | 66,874 | 14,659 |
| Chernobog wave 0, routes off | 12,786 | 14,575 | 3,197 |
| Chernobog, waves and routes off | 6,145 | 7,116 | 1,536 |

¹ One response envelope excluding its line terminator. ² Tool-text bytes divided by four, a rough budgeting estimate that varies with the tokenizer and Chinese text. Chernobog's waves alone occupy 28,396 bytes. Wave 0 returned exactly the first full-response wave, with all 400 enemies still represented in the stage totals.

## Refinements and regression coverage

- Accepted nullable stage codes and waypoint lists. This unblocked packing and retained stages without a display code. The revised workflow also adds 2 guide, 30 training, 53 hard and 85 adverse stages. All 786 retained challenge IDs share a level with their regular counterpart. The pack stores each level once. Boss rush already occurs under `act`. No playable entries matched the literal `bossrush_`, `sandbox_` or `climb_` prefixes in this stage table. [Parser test](../crates/observe/src/intel/mod.rs#L1750) · [Pack round-trip test](../crates/observe/src/intel/mod.rs#L2058) · [Weekly workflow](../.github/workflows/intel-data.yml)
- Applied the eligible phase/level trait candidate, its description override and its blackboard. Skill templates can use the skill duration when the blackboard omits it. Literal line breaks now render across lines. Enemy lookups expose raw talent parameters, preserve inherited parameters and reject missing stat levels for enemies with database entries. [Provider regression test](../crates/observe/src/intel/mod.rs#L1991) · [Text regression test](../crates/observe/src/intel/text.rs#L141)
- Removed misleading destination tiles from wait checkpoints. For example, route 17 in `act13side_05` waits for wave time 175 s, and route 21 in `act11d0_02` waits for fragment time 50 s. These affect movement after spawn. The installed pack had no play-time wait checkpoint. Added non-spawn actions and their scheduled spans to nominal wave timing. In `main_17-15` a predefined character activation appears at 71 s. The output preserves the upstream action type and alias. [Wave and route regression test](../crates/observe/src/intel/mod.rs#L1991)
- Added optional zero-based `wave_index`, preserving stage-wide times and enemy counts. Omission retains the full response. The MCP catalog documents all four facing transforms and the limits of nominal timings. [Read-only protocol regression](../crates/mcp/tests/protocol.rs#L716) · [Tool catalog](../crates/mcp/src/catalog.rs)

## Four MCP-only planning exercises

Times are seconds from battle start. Each opening assumes the queried operators are available at the returned stats, first-deployment cost, natural DP at one per second, and ordinary time-based SP recovery. Coverage counts are intersections of facing-adjusted offsets with active route starts, movement checkpoints or exits. They establish spatial reach. Travel time, targeting, kill time and intermediate path choice still need observation.

| Stage and terrain | Deployment and skill plan | Evidence and unresolved decision |
| --- | --- | --- |
| **1-7.** Red at (10,1/3/5), blue at (0,3). 23 ground and 16 high tiles. | Start with 10 DP. At 1 s spend 11 on Mountain at ground (2,3), facing right. Toggle S2 at 6 s (0/5 SP). At 12 s spend 11 on Kroos at high (1,2), facing right. Her S1 triggers after gaining 4 offensive SP. | First spawn is at 6 s, frame 180. All 24 active routes explicitly visit (2,3), including both outer lanes. Kroos covers that tile and both approaches. Two 10-second windows starting at 70 and 80 s each contain seven spawns. Exact attack count before the first block is unknown. |
| **4-4.** Red at (0,1), (0,7), (12,1), (12,6). Blue at (0,4) and (9,4). 45 ground and 12 high. | From 10 DP, Mountain at (1,4) up at 1 s, S2 at 6 s. Kroos at (8,3) right at 12 s. SilverAsh at (8,4) right at 32 s, S3 available at 47 s (75/90 SP, 30 s duration). Reserve it for observed pressure. | First two spawn groups start at 6 and 18 s. Kroos and SilverAsh cover the right exit of 12 routes. Mountain guards the ground approach beside the left exit of 14 routes, but route 0 has no intermediate waypoints. Box placement, path changes, Crownslayer's bypass and whether the right lane survives to 32 s remain open. |
| **7-18.** Four red doors at x=11. Blue at (0,6) and (5,0). 33 ground and 11 high. | From 10 DP, Mountain at (1,6) right at 1 s, S2 at 6 s. SilverAsh at (7,5) up at 21 s. S3 is ready at 36 s for a 30 s window when Patriot enters range. Nightingale at high (6,5) right at 39 s covers SilverAsh. S3 becomes available at 44 s (115/120 SP, 60 s). | Patriot spawns at 1 s and has a 37 s wait at his first stop. Other enemies start at 9 s. Mountain's tile intersects 19/33 routes. SilverAsh's rotated coverage rises from 26 to 27 on S3, including Patriot. Revive duration 60 and an invincibility parameter of 15 are exposed. The tools cannot determine when HP reaches zero, which unit receives the spear, or a safe second burst frame. |
| **TL-EX-1.** Red at (3,3), (3,4), (1,5). Blue at (8,1), (6,1). 15 ground and 21 high on the supplemental map. | Start with 15 DP. Deploy Mountain at (8,3) down at 0 s, leaving 4. Keep his base range for the two early lanes. S2 is ready at 5 s but shrinks coverage. At 16 s deploy SilverAsh at (2,1) left. S3 is ready at 31 s. Hold for the western lane, first scheduled at 60 s. | Mountain's base offsets intersect 34/40 routes at (8,3) or (8,4). S2 retains only 17 explicit intersections. SilverAsh covers (1,1) on the other six. The first pair spawns at 6/7 s. All 21 high tiles coincide with predefined instances. Ranged deployment legality on those tiles and event-device interactions need live confirmation. |

## Agent guidance scores

| Dimension | Score | What the agent can decide, and what remains uncertain |
| --- | ---: | --- |
| Spatial and terrain alignment | 4/5 | Coordinates and rotated ranges agree on the tested maps. 1-7 has a verifiable common choke. Missing recent terrain, passable-but-undeployable tiles, boxes and interior spawns limit general path reconstruction. |
| Wave and DP pacing | 3/5 | Spawn counts, nominal frames and costs give affordable openings. Chernobog starts at 50 DP with a 999,999 s recovery interval. Static times omit kill-dependent wave gates, branch selection and actual arrival times. |
| Enemy threat and mechanics | 3/5 | Flight, AoE, DEF/RES, mass and status abilities are discoverable. The amateur contestant's text explicitly describes losing stealth. Patriot's raw parameters and prose identify two forms. Machine-readable form transitions, phase-specific targeting and effective resistances remain incomplete. |
| Operator and skill modeling | 4/5 | Interpolation, SP types, base/skill ranges and phase traits distinguish several viable openers. A zero duration can describe an instant attack, stance toggle or passive skill. Thorns changes duration on later uses. These states still require interpreting prose. |
| Context efficiency and signal-to-noise | 3/5 | Median warm lookup is below 0.3 ms. One-wave Chernobog uses about 22% of the full tool text, but repeats stage-wide enemy details. The full response includes 189 routes, and a single-wave stage gains little from pagination. |

## Prioritized recommendations

1. **P0 — Observe battle state and phase transitions.** Reconcile scheduled groups with live wave, enemy position/HP, DP and ready-skill state before issuing a timed deployment or burst. Use 7-18's revive as the first acceptance case.
2. **P1 — Expose current terrain and route coverage.** Update the map release for recent EX stages. Distinguish walkability, deployability, device occupancy and box-dependent paths. Return per-route tile coverage with an explicit unknown state for unresolved paths.
3. **P2 — Reduce repeated context.** Offer a wave index with group counts, nominal time bounds and referenced routes, then fetch one route or enemy on demand. Document a plan-first lookup sequence using the existing paging and omission flags.

Verification passed with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `python .github/hygiene.py`.

## Phase 2 Optimization & Re-Evaluation

**20/25 for offline agent guidance, up from 17/25.** The release server reproduced the four-stage planning exercise’s waypoint counts on the requested placements. Chernobog’s summary fits in 6 KiB and TL-EX-1 exposes terrain from the installed intel pack. Battle outcomes and phase timing still require live observation.

### Pack and runtime

Repacked the same upstream revision `a4a8be6de10f69f96490c0d3e7282759b8b0941c` with the weekly workflow prefixes. Installed the pack in the default cache using `sync-intel --from-file` and the manifest SHA-256 `6e821b2abae870fb507291ab2d5649ceed9dcfdc5a02ff207fb5ab892067f830`. Both rows cover 3,093 stage IDs, 2,194 levels, 441 operators and 2,254 enemies. Compact terrain added 366,194 gzip bytes (+15.1%).

| Weekly pack | Gzip bytes | JSON bytes | Cold full 1-7 | Warm median | Working set before → after | Private bytes before → after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Earlier evaluation | 2,422,444 | 47,025,610 | 203.77 ms | 0.227 ms | 8.21 → 74.36 MiB | 5.56 → 83.52 MiB |
| Terrain-enabled release | 2,788,638 | 48,903,458 | 281.15 ms | 0.369 ms | 8.20 → 76.84 MiB | 5.57 → 85.59 MiB |

The new run used release stdio in read-only mode with both directory overrides cleared. Cold measures the first intel request in a fresh process with the pack on disk. Warm is the median of the next 15 full requests. An explicit call against the previous schema-v1 pack still returned dimensions and waves. Coverage on that pack returned `IntelNotFound` with a terrain-specific message.

### Exact response sizes

Each cell gives UTF-8 bytes in the MCP tool text. Parentheses give bytes saved against the new full response for the same stage. The JSON-RPC envelope is excluded.

| Query | Chernobog | 1-7 |
| --- | ---: | ---: |
| Previous full | 58,637 | 11,501 |
| New full | 59,075 | 11,651 |
| Summary | 6,056 (53,019) | 2,078 (9,573) |
| Wave 0, enemies off | 31,196 (27,879) | 9,789 (1,862) |
| Route 0 | 35,082 (23,993) | 6,486 (5,165) |
| Wave 0, routes and enemies off | 7,109 (51,966) | 4,531 (7,120) |
| Route 0, waves and enemies off | 562 (58,513) | 675 (10,976) |

On Chernobog the summary saves 52,581 bytes against the earlier full response. The earlier wave-0 response with routes off took 12,786 bytes. Omitting repeated enemies reduces that page by 5,677 bytes. Both stages’ wave and route pages matched their corresponding full-response entries, and summary wave counts summed to the full enemy totals.

### Real-data checks

| Specific placement | Base hits | Skill hits | Active routes |
| --- | ---: | ---: | ---: |
| 1-7 Mountain (2,3) Right | 24 | — | 24 |
| 1-7 Kroos (1,2) Right | 24 | — | 24 |
| 7-18 SilverAsh (7,5) Up | 26 | S3 · 27 | 33 |
| TL-EX-1 Mountain (8,3) Down | 34 | S2 · 17 | 40 |

Recommendation mode also returned five placements for each case. On TL-EX-1 it selected (8,2) Up for Mountain at base range and (8,3) Down for S2. Each terrain group matched the upstream tile grid on 1-7, 7-18, Chernobog and TL-EX-1. TL-EX-1 has 15 ground-buildable, 21 high-buildable and nine walkable undeployable tiles, including three red and two blue doors. All 21 high tiles overlap predefines. Kroos at (7,1) matched the ranged terrain but reported overlap, and her recommendation list was empty. This conservative occupancy check describes the static setup.

The release returned `infinite` for Blaze S2, `passive` for Ethan S1, `timed` for Myrtle S1 and `instant` for Kroos S1. Standalone enemy and stage-summary lookups both identified Patriot’s `revive_or_phase2`. Duck Lord had `unblockable`, the basic drone had `flying`, and the AoE caster had both `ranged` and `aoe_splash`.

### Guidance scores

| Dimension | Earlier | Revised | Basis |
| --- | ---: | ---: | --- |
| Spatial and terrain alignment | 4 | 4 | Recent terrain, occupancy checks and deterministic rotation remove manual steps. Dynamic path interiors remain unresolved. |
| Wave and DP pacing | 3 | 3 | Summary counts and frame bounds simplify lookup. Clear gates and actual costs during play still require observation. |
| Enemy threats and mechanics | 3 | 4 | Threat tags expose flight, splash, unblockability and revive phases. Effective targeting in each phase still needs interpretation. |
| Operator and skill modeling | 4 | 4 | Duration categories and alternate footprints clarify skill choice. Later activations and state-dependent effects still need the description. |
| Context efficiency | 3 | 5 | Chernobog fits the summary target. Individual route and wave pages can omit all repeated enemy details. |
