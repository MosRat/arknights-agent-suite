#[path = "../../runtime/tests/common/mod.rs"]
mod common;

use arknights_mcp::*;
use arknights_observe::analysis::scanner::BattleState::*;
use arknights_plan::StageMap;
use common::*;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Cursor, PipeReader, PipeWriter, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Factory(Mock);
impl SessionFactory for Factory {
    fn attach(&mut self, opts: &AttachOptions) -> io::Result<Attachment> {
        assert_eq!(opts.stage_id, "test");
        Ok(Attachment {
            session: Box::new(self.0.session()),
            info: json!({"pid":123}),
        })
    }
    fn stage_map(&mut self, id: &str, _dir: Option<&Path>) -> io::Result<StageMap> {
        assert_eq!(id, "other");
        Ok(board().map)
    }
}

struct Client {
    tx: PipeWriter,
    rx: BufReader<PipeReader>,
    id: u64,
}
impl Client {
    fn send(&mut self, method: &str, params: Value) -> u64 {
        self.id += 1;
        writeln!(
            self.tx,
            "{}",
            json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params})
        )
        .unwrap();
        self.id
    }
    fn receive(&mut self, id: u64) -> Value {
        let mut line = String::new();
        self.rx.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["jsonrpc"], "2.0");
        assert_eq!(v["id"], id);
        assert!(v.get("error").is_none(), "{v}");
        v["result"].clone()
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.receive(id)
    }
    fn tool(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":args}))
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let result = self.tool(name, args);
        assert_ne!(result["isError"], true, "{name}: {result}");
        text_data(&result)
    }
    fn error(&mut self, name: &str, args: Value, code: &str) -> Value {
        let result = self.tool(name, args);
        assert_eq!(result["isError"], true, "{result}");
        let data = text_data(&result);
        assert_eq!(data["code"], code, "{data}");
        assert!(data["message"].is_string() && data["hint"].is_string());
        data
    }
    fn resource(&mut self, uri: &str) -> Value {
        let r = self.rpc("resources/read", json!({"uri":uri}));
        assert_eq!(r["contents"][0]["uri"], uri);
        serde_json::from_str(r["contents"][0]["text"].as_str().unwrap()).unwrap()
    }
}
fn text_data(result: &Value) -> Value {
    assert_eq!(result["content"][0]["type"], "text");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}
fn exercise(mock: &Mock, opts: ServerOptions, client: impl FnOnce(&mut Client) + Send) {
    exercise_with_hud(mock, opts, hud::HudHandle::disabled(), client);
}
fn exercise_with_hud(
    mock: &Mock,
    opts: ServerOptions,
    handle: hud::HudHandle,
    client: impl FnOnce(&mut Client) + Send,
) {
    let (input, tx) = io::pipe().unwrap();
    let (rx, output) = io::pipe().unwrap();
    std::thread::scope(|scope| {
        let peer = scope.spawn(move || {
            client(&mut Client {
                tx,
                rx: BufReader::new(rx),
                id: 0,
            })
        });
        let mut server = Server::new(Factory(mock.clone()), opts).unwrap();
        server.set_hud(handle);
        server.serve(BufReader::new(input), output).unwrap();
        peer.join().unwrap()
    });
}
fn temp_file(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "arknights-mcp-{}-{}-{label}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}
fn decode_base64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    assert_eq!(text.len() % 4, 0);
    let mut bytes = vec![];
    for group in text.as_bytes().as_chunks::<4>().0 {
        let mut n = 0u32;
        for &c in group {
            n = (n << 6)
                | if c == b'=' {
                    0
                } else {
                    ALPHABET.iter().position(|&x| x == c).unwrap() as u32
                };
        }
        bytes.push((n >> 16) as u8);
        if group[2] != b'=' {
            bytes.push((n >> 8) as u8);
        }
        if group[3] != b'=' {
            bytes.push(n as u8);
        }
    }
    bytes
}
#[test]
fn complete_stdio_session_records_exports_restarts_and_replays() {
    let audit = temp_file("audit.jsonl");
    let plan_path = temp_file("plan.json");
    let mock = Mock::new(
        paused(1, 0),
        vec![
            paused(2, 0),
            paused(3, 1),
            paused(4, 1),
            paused(5, 1),
            paused(6, 1),
            obs(7, 1, NotInBattle),
            obs(8, 1, BeforeOrAfterBattle),
            paused(9, 0),
            paused(10, 0),
            paused(11, 1),
            paused(12, 1),
            paused(13, 1),
            paused(14, 1),
        ],
    );
    exercise(
        &mock,
        ServerOptions {
            audit_log: Some(audit.clone()),
            ..Default::default()
        },
        |c| {
            let init=c.rpc("initialize",json!({"protocolVersion":"2025-03-26","clientInfo":{"name":"test","version":"1"},"capabilities":{}}));
            assert_eq!(init["protocolVersion"], "2025-03-26");
            assert_eq!(init["capabilities"], json!({"tools":{},"resources":{}}));
            writeln!(
                c.tx,
                "{}",
                json!({"jsonrpc":"2.0","method":"notifications/initialized"})
            )
            .unwrap();
            assert_eq!(c.rpc("ping", json!({})), json!({}));
            let catalog = c.rpc("tools/list", json!({}));
            let tools = catalog["tools"].as_array().unwrap();
            assert_eq!(tools.len(), 28);
            for t in tools {
                assert!(
                    t["description"].is_string()
                        && t["inputSchema"]["properties"].is_object()
                        && t["annotations"]["readOnlyHint"].is_boolean()
                );
            }
            assert_eq!(
                c.rpc("resources/list", json!({}))["resources"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
            assert_eq!(c.ok("session_status", json!({}))["attached"], false);
            let attached = c.ok("session_attach", json!({"stage_id":"test"}));
            let map = c.ok("stage_map_info", json!({}));
            assert_eq!(map["tiles"]["ground"].as_array().unwrap().len(), 9);
            assert_eq!(
                c.ok("stage_map_info", json!({"stage_id":"other"}))["stage_id"],
                "other"
            );
            let screen = c.tool("observe_screen", json!({"max_width":80}));
            assert_eq!(screen["content"].as_array().unwrap().len(), 2);
            assert_eq!(text_data(&screen)["state_rev"], attached["state_rev"]);
            let image = &screen["content"][1];
            assert_eq!(
                (image["type"].as_str(), image["mimeType"].as_str()),
                (Some("image"), Some("image/png"))
            );
            let png = decode_base64(image["data"].as_str().unwrap());
            let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
            let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
            let frame = reader.next_frame(&mut rgb).unwrap();
            assert_eq!((frame.width, frame.height), (80, 45));
            let bound = c.ok(
                "squad_bind_slot",
                json!({"slot_index":0,"operator_name":"A","expected_rev":attached["state_rev"]}),
            );
            let stale=c.error("battle_deploy",json!({"slot_index":0,"tile":TILE,"direction":"Right","expected_rev":attached["state_rev"]}),"StaleState");
            assert_eq!(stale["current_rev"], bound["state_rev"]);
            assert_eq!(stale["current_frame"], 0);
            let deploy=c.ok("battle_deploy",json!({"operator_name":"A","tile":TILE,"direction":"Right","expected_rev":stale["current_rev"]}));
            let advanced = c.ok(
                "battle_advance",
                json!({"delta_frames":1,"expected_rev":deploy["state_rev"]}),
            );
            assert_eq!(advanced["confirmed_frame"], 1);
            let skill = c.ok(
                "battle_skill",
                json!({"operator_name":"A","expected_rev":advanced["state_rev"]}),
            );
            let end = c.ok(
                "battle_retreat",
                json!({"tile":TILE,"expected_rev":skill["state_rev"]}),
            );
            assert_eq!(
                c.resource("arknights://session/state")["deployed"],
                json!({})
            );
            assert_eq!(c.resource("arknights://stage/map"), map);
            assert_eq!(
                c.resource("arknights://session/trace")["entries"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            ); // includes rejected stale attempt
            let export = c.ok(
                "trace_export_plan",
                json!({"title":"round trip","output_path":plan_path}),
            );
            assert_eq!(export["valid"], true);
            assert_eq!(export["plan"]["plan"]["mode"], "frame_exact");
            assert_eq!(export["plan"]["actions"].as_array().unwrap().len(), 3);
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&plan_path).unwrap()).unwrap(),
                export["plan"]
            );
            assert_eq!(
                c.ok(
                    "plan_validate",
                    json!({"plan_path":plan_path,"stage_id":"test"})
                )["valid"],
                true
            );
            let restarted = c.ok("stage_restart", json!({"expected_rev":end["state_rev"]}));
            assert_eq!(restarted["confirmed_frame"], 0);
            assert!(
                c.resource("arknights://session/trace")["entries"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            c.ok(
                "squad_bind_slot",
                json!({"slot_index":0,"operator_name":"A","expected_rev":restarted["state_rev"]}),
            );
            let replay = c.ok("plan_replay", json!({"plan_json":export["plan"]}));
            assert_eq!(replay["outcome"], "Completed", "{replay}");
            let actions = replay["action_results"].as_array().unwrap();
            assert_eq!(actions.len(), 3);
            assert!(
                actions
                    .iter()
                    .all(|a| a["status"] == "Confirmed" && a["drift_frames"] == 0)
            );
            assert_eq!(c.ok("session_abort", json!({}))["aborted"], true);
            assert_eq!(c.ok("session_status", json!({}))["aborted"], true);
        },
    );
    assert_eq!(mock.log().inputs.len(), 11);
    let audit_rows: Vec<Value> = fs::read_to_string(&audit)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(audit_rows.len(), 18);
    for row in &audit_rows {
        assert!(
            row["time_unix_ms"].is_u64()
                && row["elapsed_ms"].is_u64()
                && row["arguments"].is_object()
                && row["tool"].is_string()
        );
        assert_eq!(row["success"], row["error_code"].is_null());
    }
    assert!(audit_rows.iter().any(|r| r["error_code"] == "StaleState"));
    fs::remove_file(audit).unwrap();
    fs::remove_file(plan_path).unwrap();
}

#[test]
fn read_only_guards_cover_session_and_server_modes() {
    for global in [true, false] {
        let mock = Mock::new(paused(1, 0), vec![]);
        exercise(
            &mock,
            ServerOptions {
                read_only: global,
                ..Default::default()
            },
            |c| {
                let live = c.ok(
                    "session_attach",
                    json!({"stage_id":"test","read_only":!global}),
                );
                assert_eq!(live["read_only"], true);
                for (name, args) in [
                    (
                        "squad_bind_slot",
                        json!({"operator_name":"A","slot_index":0}),
                    ),
                    ("battle_set_paused", json!({"paused":false})),
                    ("battle_advance", json!({"to_frame":2})),
                    (
                        "battle_deploy",
                        json!({"tile":TILE,"direction":"Down","slot_index":0}),
                    ),
                    ("battle_skill", json!({"tile":TILE})),
                    ("battle_retreat", json!({"tile":TILE})),
                    ("battle_toggle_speed", json!({})),
                    ("stage_restart", json!({})),
                ] {
                    let mut args = args;
                    args["expected_rev"] = live["state_rev"].clone();
                    args["dry_run"] = true.into();
                    c.error(name, args, "ReadOnly");
                }
                c.error(
                    "trace_export_plan",
                    json!({"output_path":"denied.json"}),
                    "ReadOnly",
                );
                let doc = json!({"stage_name":"test","actions":[{"type":"Output","frame":0}]});
                c.error("plan_replay", json!({"plan_json":doc}), "ReadOnly");
                assert_eq!(
                    c.ok("plan_replay", json!({"plan_json":doc,"dry_run":true}))["action_results"]
                        [0]["status"],
                    "Planned"
                );
            },
        );
        assert!(mock.log().inputs.is_empty() && mock.log().costs.is_empty());
    }
}

#[test]
fn global_dry_run_forces_preview_and_validates_exclusive_arguments() {
    let mock = Mock::new(paused(1, 0), vec![]);
    exercise(
        &mock,
        ServerOptions {
            dry_run: true,
            ..Default::default()
        },
        |c| {
            let rev = c.ok("session_attach", json!({"stage_id":"test"}))["state_rev"].clone();
            for (tool, args) in [
                ("battle_advance", json!({"to_frame":2})),
                ("stage_restart", json!({})),
                ("battle_toggle_speed", json!({})),
                ("battle_set_paused", json!({"paused":false})),
                (
                    "battle_deploy",
                    json!({"slot_index":0,"tile":TILE,"direction":"Left"}),
                ),
                (
                    "squad_bind_slot",
                    json!({"slot_index":0,"operator_name":"A"}),
                ),
                ("battle_skill", json!({"tile":TILE})),
            ] {
                let mut args = args;
                args["dry_run"] = false.into();
                args["expected_rev"] = rev.clone();
                let r = c.ok(tool, args);
                assert_eq!(r["dry_run"], true);
                assert_eq!(r["state_rev"], rev);
                assert!(r["planned_steps"].is_array());
            }
            let state = c.ok("observe_state", json!({}));
            assert_eq!(state["deployed"], json!({}));
            assert_eq!(state["slots"][0]["binding"], "Unbound");
            c.error(
                "battle_advance",
                json!({"expected_rev":rev,"to_frame":1,"delta_frames":1}),
                "InvalidArguments",
            );
            c.error("plan_validate", json!({}), "InvalidArguments");
            assert_eq!(
                c.ok("plan_validate", json!({"plan_json":{"actions":"invalid"}}))["valid"],
                false
            );
            let doc = json!({"stage_name":"test","actions":[{"type":"Deploy","slot_index":0,"name":"A","location":TILE,"direction":"Up","frame":1}]});
            let report = c.ok("plan_replay", json!({"plan_json":doc,"dry_run":false}));
            assert_eq!(report["action_results"][0]["status"], "Planned");
            let path = temp_file("preview.json");
            c.ok("trace_export_plan", json!({"output_path":path}));
            assert!(!path.exists());
            assert_eq!(c.ok("session_status", json!({}))["recorded_actions"], 0);
        },
    );
    assert!(mock.log().inputs.is_empty() && mock.log().costs.is_empty());
    assert_eq!(mock.log().size_queries, 0);
}

#[test]
fn abort_interrupts_in_flight_restart_over_the_same_stream() {
    let mock = Mock::new(paused(1, 0), vec![]);
    let (started, waiting) = std::sync::mpsc::channel();
    mock.notify_on_wait(started);
    exercise(&mock, Default::default(), move |c| {
        let state = c.ok("session_attach", json!({"stage_id":"test"}));
        let restart = c.send(
            "tools/call",
            json!({"name":"stage_restart","arguments":{"expected_rev":state["state_rev"]}}),
        );
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        let abort = c.send(
            "tools/call",
            json!({"name":"session_abort","arguments":{"reason":"operator stop"}}),
        );
        assert_eq!(text_data(&c.receive(restart))["code"], "Aborted");
        assert_eq!(text_data(&c.receive(abort))["aborted"], true);
    });
    assert_eq!(mock.log().inputs.len(), 1);
}

#[test]
fn hud_pairs_calls_and_announces_abort_before_slow_call_returns() {
    use hud::{CallOutcome, HudEvent::*, HudHandle};
    let mock = Mock::new(paused(90, 7), vec![]);
    let (waiting_tx, waiting_rx) = std::sync::mpsc::channel();
    mock.notify_on_wait(waiting_tx);
    let (hud, events) = HudHandle::channel();
    exercise_with_hud(&mock, Default::default(), hud, move |c| {
        let rev = c.ok("session_attach", json!({"stage_id":"test"}))["state_rev"].clone();
        c.ok("battle_deploy", json!({"slot_index":0,"tile":TILE,"direction":"Right","expected_rev":rev,"dry_run":true}));
        c.ok("session_status", json!({}));
        c.error("battle_deploy", json!({}), "InvalidArguments");
        let slow = c.send(
            "tools/call",
            json!({"name":"stage_restart","arguments":{"expected_rev":rev}}),
        );
        waiting_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let stop = c.send(
            "tools/call",
            json!({"name":"session_abort","arguments":{"reason":"急停"}}),
        );
        assert_eq!(text_data(&c.receive(slow))["code"], "Aborted");
        assert_eq!(text_data(&c.receive(stop))["aborted"], true);
    });
    let mut events = events.into_iter().peekable();
    assert!(
        matches!(events.next(), Some(ServerConfigured { transport, .. }) if transport == "stdio")
    );
    assert!(
        matches!(events.next(), Some(CallStarted { seq:1, tool, .. }) if tool == "session_attach")
    );
    assert!(
        matches!(events.next(), Some(Attached { pid:Some(123), hwnd:None, stage_id:Some(id), .. }) if id == "test")
    );
    assert!(matches!(
        events.next(),
        Some(Snapshot { frame: Some(7), .. })
    ));
    while matches!(events.peek(), Some(Snapshot { .. })) {
        events.next();
    }
    assert!(matches!(
        events.next(),
        Some(CallFinished {
            seq: 1,
            outcome: CallOutcome::Ok,
            ..
        })
    ));
    assert!(
        matches!(events.next(), Some(CallStarted { seq:2, summary, .. }) if summary.ends_with("Right (dry)"))
    );
    assert!(matches!(
        events.next(),
        Some(Snapshot { frame: Some(7), .. })
    ));
    assert!(matches!(
        events.next(),
        Some(CallFinished {
            seq: 2,
            outcome: CallOutcome::DryRun,
            ..
        })
    ));
    assert!(matches!(events.next(), Some(CallStarted { seq: 3, .. })));
    assert!(
        matches!(events.next(), Some(Snapshot { frame:Some(7), battle_state:Some(state), .. }) if state == "1x_paused")
    );
    assert!(matches!(events.next(), Some(CallFinished { seq: 3, .. })));
    assert!(matches!(events.next(), Some(CallStarted { seq: 4, .. })));
    assert!(
        matches!(events.next(), Some(CallFinished { seq:4, outcome:CallOutcome::Error(code), .. }) if code == "InvalidArguments")
    );
    assert!(
        matches!(events.next(), Some(CallStarted { seq:5, tool, .. }) if tool == "stage_restart")
    );
    assert!(
        matches!(events.next(), Some(CallStarted { seq:6, tool, .. }) if tool == "session_abort")
    );
    assert_eq!(
        events.next(),
        Some(Aborted {
            reason: Some("急停".into())
        })
    );
    for seq in [5, 6] {
        assert!(
            matches!(events.next(), Some(CallFinished { seq:s, outcome:CallOutcome::Aborted, .. }) if s == seq)
        );
    }
    assert_eq!(events.next(), None);
}

#[test]
fn failed_replay_retains_the_complete_report_and_preview_controls() {
    let mock = Mock::new(
        paused(1, 0),
        vec![
            obs(2, 0, TwoXPaused),
            obs(3, 1, TwoXRunning),
            obs(4, 1, TwoXPaused),
        ],
    );
    exercise(&mock, Default::default(), |c| {
        let rev = c.ok("session_attach", json!({"stage_id":"test"}))["state_rev"].clone();
        let toggle = c.ok("battle_toggle_speed", json!({"expected_rev":rev}));
        let resumed = c.ok(
            "battle_set_paused",
            json!({"expected_rev":toggle["state_rev"], "paused":false}),
        );
        c.ok(
            "battle_set_paused",
            json!({"expected_rev":resumed["state_rev"], "paused":true}),
        );
        let document =
            json!({"stage_name":"test","actions":[{"type":"Output","frame":1}]}).to_string();
        assert_eq!(
            c.ok("plan_validate", json!({"plan_json":document}))["valid"],
            true
        );
        let error = c.error("plan_replay", json!({"plan_json":document}), "ReplayFailed");
        assert_eq!(error["report"]["outcome"], "Failed");
        assert_eq!(
            error["report"]["failure_context"]["snapshot"]["sample"]["battle_state"],
            "2x_paused"
        );
    });
    assert_eq!(mock.log().inputs.len(), 3);
}

fn write_intel_fixture(root: &Path) {
    let gd = root.join("zh_CN").join("gamedata");
    let excel = gd.join("excel");
    let levels = gd.join("levels");
    fs::create_dir_all(levels.join("obt/main")).unwrap();
    fs::create_dir_all(levels.join("enemydata")).unwrap();
    fs::create_dir_all(&excel).unwrap();

    fs::write(
        excel.join("range_table.json"),
        json!({ "1-1": { "grids": [{ "row": 0, "col": 0 }, { "row": 0, "col": 1 }] } }).to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("character_table.json"),
        json!({
            "char_151_myrtle": {
                "name": "桃金娘",
                "appellation": "Myrtle",
                "profession": "PIONEER",
                "rarity": "TIER_4",
                "position": "MELEE",
                "phases": [{
                    "rangeId": "1-1",
                    "maxLevel": 70,
                    "attributesKeyFrames": [
                        { "level": 1, "data": { "maxHp": 1000, "atk": 300, "def": 150, "cost": 10, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } },
                        { "level": 70, "data": { "maxHp": 1565, "atk": 520, "def": 300, "cost": 10, "blockCnt": 1, "baseAttackTime": 1.3, "respawnTime": 70 } }
                    ]
                }],
                "skills": [{ "skillId": "skchr_myrtle_1" }]
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("skill_table.json"),
        json!({
            "skchr_myrtle_1": {
                "levels": [{
                    "name": "支援号令·β型",
                    "description": "回复<@ba.vup>{cost}</>点费用",
                    "skillType": "MANUAL",
                    "duration": 8.0,
                    "spData": { "spType": "INCREASE_WITH_TIME", "spCost": 22, "initSp": 13, "maxChargeTime": 1 },
                    "blackboard": [{ "key": "cost", "value": 14.0 }]
                }]
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("enemy_handbook_table.json"),
        json!({
            "enemyData": {
                "enemy_1000_gopro": {
                    "enemyIndex": "O1",
                    "name": "源石虫",
                    "enemyLevel": "NORMAL",
                    "abilityList": [{ "text": "无法被阻挡" }]
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        levels.join("enemydata/enemy_database.json"),
        json!({
            "enemies": [{
                "Key": "enemy_1000_gopro",
                "Value": [{
                    "level": 0,
                    "enemyData": {
                        "name": { "m_defined": true, "m_value": "源石虫" },
                        "applyWay": { "m_defined": true, "m_value": "MELEE" },
                        "motion": { "m_defined": true, "m_value": "WALK" },
                        "attributes": { "maxHp": { "m_defined": true, "m_value": 550.0 } }
                    }
                }]
            }]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        excel.join("stage_table.json"),
        json!({
            "stages": {
                "test": {
                    "stageId": "test",
                    "levelId": "Obt/Main/level_test",
                    "code": "T-1",
                    "name": "测试关",
                    "apCost": 6
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        levels.join("obt/main/level_test.json"),
        json!({
            "options": { "characterLimit": 8, "maxLifePoint": 3, "initialCost": 10, "maxCost": 99, "costIncreaseTime": 1.0 },
            "mapData": { "map": [[0, 1], [0, 1]], "tiles":[{"buildableType":"MELEE","tileKey":"tile_road"},{"buildableType":"NONE","passableMask":"ALL","tileKey":"tile_floor"}] },
            "enemyDbRefs": [{ "id": "enemy_1000_gopro", "level": 0 }],
            "routes": [{
                "motionMode": "WALK",
                "startPosition": { "row": 1, "col": 0 },
                "endPosition": { "row": 0, "col": 1 },
                "checkpoints": []
            }],
            "waves": [{
                "preDelay": 1.0,
                "postDelay": 0.0,
                "fragments": [{
                    "preDelay": 0.0,
                    "actions": [{ "actionType": "SPAWN", "key": "enemy_1000_gopro", "count": 2, "preDelay": 0.0, "interval": 1.0, "routeIndex": 0 }]
                }]
            }, {"preDelay":4,"fragments":[{"actions":[{"actionType":"ACTIVATE_PREDEFINED","key":"test"}]}]}]
        })
        .to_string(),
    )
    .unwrap();
}

#[test]
fn intel_tools_and_resource_work_offline_and_in_read_only_mode() {
    let dir = temp_file("intel");
    fs::create_dir_all(&dir).unwrap();
    write_intel_fixture(&dir);
    let mock = Mock::new(obs(1, 0, OneXPaused), vec![]);
    let opts = ServerOptions {
        read_only: true,
        gamedata_dir: Some(dir.clone()),
        ..Default::default()
    };
    exercise(&mock, opts, |c| {
        // Offline queries work in read-only mode before attaching.
        let stage = c.ok("intel_stage", json!({"stage_id":"T-1"}));
        assert_eq!(stage["stage_id"], "test");
        assert_eq!(stage["detail_level"], "full");
        assert_eq!(stage["enemies"][0]["count"], 2);
        assert_eq!(stage["waves"][0]["spawns"][0]["start_frame_30fps"], 30);
        assert_eq!(stage["routes"][0]["start"], json!([0, 0]));
        assert_eq!(stage["routes"][0]["end"], json!([1, 1]));
        let page = c.ok(
            "intel_stage",
            json!({"stage_id":"T-1","wave_index":1,"include_routes":false}),
        );
        assert_eq!(page["waves"], json!([stage["waves"][1]]));
        assert_eq!(page["enemies"], stage["enemies"]);
        assert!(page.get("routes").is_none());
        c.error(
            "intel_stage",
            json!({"stage_id":"T-1","wave_index":2}),
            "InvalidArguments",
        );
        c.error(
            "intel_stage",
            json!({"stage_id":"T-1","wave_index":0,"include_waves":false}),
            "InvalidArguments",
        );

        let summary = c.ok(
            "intel_stage",
            json!({"stage_id":"T-1","detail":"summary","include_terrain":true}),
        );
        assert!(summary.get("waves").is_none() && summary.get("routes").is_none());
        assert_eq!(summary["wave_summaries"][0]["spawn_count"], 2);
        assert_eq!(summary["wave_summaries"][1]["non_spawn_events"], 1);
        assert_eq!(
            summary["enemies"][0]["mechanic_tags"],
            json!(["unblockable"])
        );
        assert_eq!(summary["route_summary"]["active_route_count"], 1);
        assert_eq!(
            summary["terrain"]["ground_passable_only"],
            json!([[1, 0], [1, 1]])
        );
        let route = c.ok(
            "intel_stage",
            json!({"stage_id":"T-1","detail":"summary","route_index":0,"include_enemies":false}),
        );
        assert_eq!(route["routes"], stage["routes"]);
        assert!(route.get("enemies").is_none());
        c.error(
            "intel_stage",
            json!({"stage_id":"T-1","route_index":1}),
            "InvalidArguments",
        );
        let placement = c.ok(
            "intel_coverage",
            json!({"stage_id":"T-1","operator":"Myrtle","tile":[0,1],"direction":"Up"}),
        );
        assert_eq!(placement["covered_tiles"], json!([[0, 0], [0, 1]]));
        assert_eq!(placement["covered_routes"], json!([0]));
        assert_eq!(placement["tile_legality"]["legal"], true);
        let ranked = c.ok(
            "intel_coverage",
            json!({"stage_id":"T-1","operator":"Myrtle","top_k":1}),
        );
        assert_eq!(ranked["placements"].as_array().unwrap().len(), 1);
        assert_eq!(ranked["placements"][0]["explicit_route_hits"], 1);
        c.error(
            "intel_coverage",
            json!({"stage_id":"T-1","operator":"Myrtle","tile":[0,1]}),
            "InvalidArguments",
        );
        c.error(
            "intel_coverage",
            json!({"stage_id":"T-1","operator":"Myrtle","tile":[0,1],"direction":"None"}),
            "InvalidArguments",
        );
        let oob = c.ok(
            "intel_coverage",
            json!({"stage_id":"T-1","operator":"Myrtle","tile":[99,99],"direction":"Right"}),
        );
        assert_eq!(oob["tile_legality"]["in_bounds"], false);
        assert_eq!(oob["tile_legality"]["legal"], false);
        let op = c.ok("intel_operator", json!({"operator":"桃金娘"}));
        assert_eq!(op["skills"][0]["duration_kind"], "timed");
        assert_eq!(op["id"], "char_151_myrtle");
        assert_eq!(op["stats"]["max_hp"], 1565);
        assert_eq!(op["attack_range_right"], json!([[0, 0], [1, 0]]));
        assert_eq!(op["skills"][0]["description"], "回复14点费用");

        let enemy = c.ok("intel_enemy", json!({"enemy":"源石虫"}));
        assert_eq!(enemy["id"], "enemy_1000_gopro");
        assert_eq!(enemy["stats"]["max_hp"], 550);

        let search = c.ok("intel_search", json!({"query":"桃"}));
        assert_eq!(search["operators"][0]["id"], "char_151_myrtle");

        c.error("intel_stage", json!({}), "NotAttached");
        c.error(
            "intel_operator",
            json!({"operator":"不存在的干员"}),
            "IntelNotFound",
        );

        // After attaching, intel_stage({}) and arknights://stage/intel resolve the loaded stage.
        c.ok("session_attach", json!({"stage_id":"test"}));
        let attached_stage = c.ok("intel_stage", json!({"include_routes":false}));
        assert_eq!(attached_stage["stage_id"], "test");
        assert!(attached_stage.get("routes").is_none());

        let res = c.resource("arknights://stage/intel");
        assert_eq!(res["stage_id"], "test");
        assert_eq!(res["enemies"][0]["name"], "源石虫");
    });
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compact_state_range_overlay_profile_and_batch_binding_work_end_to_end() {
    let dir = temp_file("phase3");
    fs::create_dir_all(&dir).unwrap();
    write_intel_fixture(&dir);
    let profile_path = dir.join("profile.json");

    // 1. Read-only mode permits squad_profile_get (missing file returns empty without creating it)
    //    and rejects squad_profile_update and squad_bind_batch.
    let ro_mock = Mock::new(obs(1, 0, OneXPaused), vec![]);
    exercise(
        &ro_mock,
        ServerOptions {
            read_only: true,
            gamedata_dir: Some(dir.clone()),
            profile_path: Some(profile_path.clone()),
            ..Default::default()
        },
        |c| {
            let empty = c.ok("squad_profile_get", json!({}));
            assert_eq!(empty["exists"], false);
            assert!(!profile_path.exists());
            c.error(
                "squad_profile_update",
                json!({"operators":{"桃金娘":{"elite":1,"level":30,"skill_level":5}}}),
                "ReadOnly",
            );
            let rev = c.ok("session_attach", json!({"stage_id":"test"}))["state_rev"].clone();
            c.error(
                "squad_bind_batch",
                json!({"expected_rev":rev,"bindings":[{"slot_index":0,"operator_name":"桃金娘"}]}),
                "ReadOnly",
            );
        },
    );

    // 2. Writable mode: update profile, query intel with use_profile, batch bind from squad preset,
    //    verify compact & since_rev polling, and render range/preview overlay on observe_screen.
    let mock = Mock::new(obs(1, 0, OneXPaused), vec![]);
    exercise(
        &mock,
        ServerOptions {
            gamedata_dir: Some(dir.clone()),
            profile_path: Some(profile_path.clone()),
            ..Default::default()
        },
        |c| {
            let updated = c.ok(
                "squad_profile_update",
                json!({
                    "operators": { "桃金娘": { "elite": 0, "level": 35, "skill_index": 1, "skill_level": 1 } },
                    "squads": { "farm": [{ "slot_index": 0, "operator_name": "桃金娘" }, { "slot_index": 1, "operator_name": "山" }] }
                }),
            );
            assert_eq!(updated["written"], true);
            assert!(profile_path.is_file());

            let op_prof = c.ok(
                "intel_operator",
                json!({"operator":"桃金娘","use_profile":true}),
            );
            assert_eq!(op_prof["evaluated_at"]["level"], 35);

            let rev = c.ok("session_attach", json!({"stage_id":"test"}))["state_rev"]
                .as_u64()
                .unwrap();

            // Atomic batch bind rejects duplicates without mutating state_rev.
            c.error(
                "squad_bind_batch",
                json!({
                    "expected_rev": rev,
                    "bindings": [
                        {"slot_index": 0, "operator_name": "桃金娘"},
                        {"slot_index": 0, "operator_name": "山"}
                    ]
                }),
                "UnresolvedTarget",
            );

            // Bind whole squad preset in one revision.
            let bound = c.ok(
                "squad_bind_batch",
                json!({"expected_rev": rev, "squad_name": "farm"}),
            );
            let new_rev = bound["state_rev"].as_u64().unwrap();
            assert!(new_rev > rev);

            // Compact state and conditional since_rev polling.
            let compact = c.ok("observe_state", json!({"detail":"compact"}));
            assert_eq!(compact["summary"]["can_step_frames"], true);
            assert_eq!(compact["summary"]["bound_slot_count"], 2);
            assert_eq!(compact["slots"][0]["operator_name"], "桃金娘");
            assert_eq!(compact["slots"][1]["operator_name"], "山");

            let unchanged = c.ok("observe_state", json!({"since_rev": new_rev}));
            assert_eq!(unchanged["unchanged"], true);
            assert_eq!(unchanged["state_rev"], new_rev);

            // Screen capture with preview_deploy range overlay renders PNG cleanly.
            let screen = c.tool(
                "observe_screen",
                json!({
                    "overlay": "tile_grid",
                    "max_width": 80,
                    "show_ranges": true,
                    "preview_deploy": { "operator_name": "桃金娘", "tile": [0, 1], "direction": "Right" }
                }),
            );
            assert_ne!(screen["isError"], true, "{screen}");
            let meta = text_data(&screen);
            assert_eq!(meta["range_overlays_drawn"], 1);
            assert_eq!(screen["content"][1]["mimeType"], "image/png");

            // Out-of-bounds preview origin is rejected.
            c.error(
                "observe_screen",
                json!({
                    "preview_deploy": { "operator_name": "桃金娘", "tile": [99, 99], "direction": "Right" }
                }),
                "InvalidArguments",
            );

            // Corrupt profile surfaces ProfileError when use_profile:true is requested.
            fs::write(&profile_path, b"{not valid json").unwrap();
            c.error(
                "intel_operator",
                json!({"operator":"桃金娘","use_profile":true}),
                "ProfileError",
            );
        },
    );
    let _ = fs::remove_dir_all(&dir);
}
