use arknights_plan::*;
use serde_json::{Value, json};
#[test]
fn retreat_checks_name_before_releasing_tile() {
    let doc = parse_json(
        r#"{"stage_name":"test","actions":[
        {"type":"Deploy","name":"A","location":[0,0],"direction":"Up","frame":0},
        {"type":"Retreat","name":"B","location":[0,0],"frame":1},
        {"type":"Retreat","name":"A","location":[1,0],"frame":2},
        {"type":"Retreat","name":"A","location":[0,0],"frame":3}
    ]}"#,
    )
    .unwrap();
    let result = compile(&doc, None);
    assert_eq!(
        result
            .diagnostics
            .iter()
            .filter(|d| d.code == "E_OPERATOR_LIFECYCLE")
            .map(|d| d.action_index.unwrap())
            .collect::<Vec<_>>(),
        [1, 2]
    );
}
#[test]
fn design_example_compiles_and_unknown_fields_round_trip() {
    let fixture = r#"{
  "schema_version": 1,
  "stage_name": "main_01-07",
  "doc": {
    "title": "1-7 Agent 探索并锁帧验证配置",
    "details": "包含绝对逻辑帧触发、部署朝向、装置技能与断言校验"
  },
  "plan": {
    "mode": "frame_exact",
    "speed_policy": "1x",
    "after_last_action": "pause",
    "cost_recovery_required": 1.0,
    "ui_scaler_hint": 1.0,
    "deferred_targets": ["召唤物A"],
    "assumptions": {
      "notes": "桃金娘 1 技能专三，无潜能要求"
    }
  },
  "opers": [
    { "name": "桃金娘", "skill": 1, "skill_usage": 0 }
  ],
  "actions": [
    {
      "id": "act-001",
      "type": "Deploy",
      "trigger": { "kind": "frame", "frame": 10 },
      "name": "桃金娘",
      "location": [3, 2],
      "direction": "Right",
      "expect": { "battle_state": "1x_paused" },
      "doc": "第 10 帧部署回费"
    },
    {
      "id": "act-002",
      "type": "Skill",
      "trigger": { "kind": "frame", "frame": 40 },
      "name": "桃金娘",
      "doc": "第 40 帧开技能"
    },
    {
      "id": "act-003",
      "type": "Skill",
      "trigger": { "kind": "frame", "frame": 120 },
      "name": "留声机",
      "location": [5, 3],
      "doc": "带显式 location 的 Skill 表示地图装置"
    },
    {
      "id": "act-004",
      "type": "Retreat",
      "trigger": { "kind": "frame", "frame": 160 },
      "name": "桃金娘"
    },
    {
      "id": "act-005",
      "type": "Assert",
      "trigger": { "kind": "frame", "frame": 180 },
      "expect": { "battle_state": "1x_paused" }
    }
  ]
}"#;
    let mut value: Value = serde_json::from_str(fixture).unwrap();
    value["actions"][0]["custom"] = json!({"key":42});
    let doc = parse_json(&value.to_string()).unwrap();
    let result = compile(&doc, None);
    assert!(result.plan.is_some(), "{:?}", result.diagnostics);
    let exported: Value = serde_json::from_str(&to_json(&doc).unwrap()).unwrap();
    assert_eq!(
        exported["actions"][0]["custom"],
        value["actions"][0]["custom"]
    );
    assert_eq!(exported["actions"][0]["location"], json!([3, 2]));
}

#[test]
fn lifecycle_and_frame_order_errors_prevent_execution() {
    let doc=parse_json(r#"{"stage_name":"1-7","actions":[{"type":"技能","name":"A","frame":3},{"type":"部署","frame":2,"name":"A"}]}"#).unwrap();
    let result = compile(&doc, None);
    assert!(result.plan.is_none());
    for code in ["E_OPERATOR_LIFECYCLE", "E_FRAME_ORDER", "E_DEPLOY_PARAMS"] {
        assert!(result.diagnostics.iter().any(|d| d.code == code));
    }
}

#[test]
fn trace_export_uses_only_confirmed_frames() {
    let doc = parse_json(r#"{"stage_name":"1-7","actions":[{"type":"输出","frame":3}]}"#).unwrap();
    let entries = [
        TraceStatus::Failed,
        TraceStatus::Confirmed,
        TraceStatus::Cancelled,
    ]
    .into_iter()
    .map(|status| TraceEntry {
        status,
        confirmed_frame: Some(7),
        action: doc.actions[0].clone(),
    })
    .collect();
    let trace = SessionTrace {
        stage_name: "1-7".into(),
        opers: vec![],
        plan: doc.plan,
        entries,
    };
    let export = distill_trace_to_plan(&trace, DistillOptions::default());
    assert_eq!(export.actions.len(), 1);
    assert!(matches!(
        export.actions[0].trigger,
        Trigger::Frame { frame: 7 }
    ));
}

#[test]
fn stage_map_json_preserves_cells_and_rejects_duplicates() {
    let map = StageMap {
        width: 4,
        height: 3,
        tiles: [
            ([2, 1].into(), TileKind::DoorBlue),
            ([0, 0].into(), TileKind::High),
        ]
        .into(),
    };
    let restored: StageMap = serde_json::from_str(&serde_json::to_string(&map).unwrap()).unwrap();
    assert_eq!(restored, map);
    assert_eq!(restored.tile_at([2, 1].into()), Some(TileKind::DoorBlue));
    let mut value = serde_json::to_value(map).unwrap();
    value["tiles"][1] = value["tiles"][0].clone();
    assert!(serde_json::from_value::<StageMap>(value).is_err());
}
#[test]
fn device_skills_and_tile_occupancy() {
    let deploy =
        |name| json!({"type":"Deploy","name":name,"location":[1,2],"direction":"下","frame":9});
    let parse = |actions: Value| {
        parse_json(&json!({"stage_name":"test","actions":actions}).to_string()).unwrap()
    };
    let device = json!({"type":"Skill","name":"device","location":[0,0],"frame":9});
    let retreat = json!({"type":"Retreat","location":[1,2],"frame":9});
    let result = compile(
        &parse(json!([device, deploy("A"), retreat, deploy("B")])),
        None,
    );
    assert!(result.plan.is_some());
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|d| d.action_index == Some(0) && d.code == "W_UNDECLARED")
    );
    let result = compile(
        &parse(json!([deploy("A"),deploy("B"),retreat,{"type":"Skill","name":"A","frame":9}])),
        None,
    );
    for code in ["E_TILE_OCCUPIED", "E_OPERATOR_LIFECYCLE"] {
        let diag = result.diagnostics.iter().find(|d| d.code == code).unwrap();
        assert_eq!(
            *diag,
            serde_json::from_value(serde_json::to_value(diag).unwrap()).unwrap()
        );
    }
}
#[test]
fn copilot_extensions_round_trip_and_report_the_action_even_without_frames() {
    let schema = plan_json_schema();
    let variants = schema["$defs"]["action"]["properties"]["type"]["enum"]
        .as_array()
        .unwrap();
    for ty in [
        "SpeedUp",
        "BulletTime",
        "SkillUsage",
        "SkillDaemon",
        "MoveCamera",
        "DrawCard",
        "CheckIfStartOver",
        "ResetStopwatch",
        "SetUnitLocation",
    ] {
        assert!(variants.contains(&json!(ty)));
        let action = json!({"type":ty,"distance":[0.5,-4],"kills":2,"custom":{"flag":true}});
        let doc = parse_json(&json!({"stage_name":"test","actions":[action]}).to_string()).unwrap();
        let encoded = to_json(&doc).unwrap();
        let round_trip = parse_json(&encoded).unwrap();
        assert_eq!(to_json(&round_trip).unwrap(), encoded);
        let exported: Value = serde_json::from_str(&encoded).unwrap();
        for (key, val) in action.as_object().unwrap() {
            assert_eq!(&exported["actions"][0][key], val);
        }
        let result = compile(&doc, None);
        assert!(result.plan.is_none());
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error
                    && d.action_index == Some(0)
                    && d.message.contains(ty))
        );
    }
    for (alias, dir) in [
        ("uP", Direction::Up),
        ("下", Direction::Down),
        ("左", Direction::Left),
        ("右", Direction::Right),
        ("无", Direction::None),
    ] {
        assert_eq!(
            serde_json::from_value::<Direction>(json!(alias)).unwrap(),
            dir
        );
    }
    assert_eq!(
        schema["properties"]["actions"]["items"]["$ref"],
        "#/$defs/action"
    );
    assert_eq!(
        schema["$defs"]["action"]["properties"]["trigger"]["oneOf"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn map_bounds_and_buildability_diagnostics_use_the_imported_cells() {
    let map = StageMap {
        width: 3,
        height: 1,
        tiles: [
            ([0, 0].into(), TileKind::DoorRed),
            ([1, 0].into(), TileKind::Forbidden),
            ([2, 0].into(), TileKind::Ground),
        ]
        .into(),
    };
    for (location, expected) in [
        ([0, 0], Some("E_TILE_FORBIDDEN")),
        ([1, 0], Some("E_TILE_FORBIDDEN")),
        ([3, 0], Some("E_TILE_BOUNDS")),
        ([2, 0], None),
    ] {
        let doc:PlanDocument=serde_json::from_value(json!({"stage_name":"test","actions":[{"frame":1,"name":"A","location":location,"direction":"uP"}]})).unwrap();
        let result = compile(&doc, Some(&map));
        assert_eq!(
            result
                .diagnostics
                .iter()
                .find(|d| d.severity == Severity::Error)
                .map(|d| d.code.as_str()),
            expected
        );
        assert_eq!(result.plan.is_some(), expected.is_none());
    }
}
