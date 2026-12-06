use serde_json::{Value, json};

/// Draft 2020-12 editing schema. Execution constraints are checked by compile().
pub fn plan_json_schema() -> Value {
    let string = json!({"type":["string","null"]});
    let uint = json!({"type":"integer","minimum":0});
    let optional_uint = json!({"type":["integer","null"],"minimum":0});
    let byte = json!({"type":["integer","null"],"minimum":0,"maximum":255});
    let signed = json!({"type":["integer","null"],"minimum":-2147483648_i64,"maximum":2147483647});
    let actions = [
        "Deploy",
        "部署",
        "Skill",
        "技能",
        "Retreat",
        "撤退",
        "Assert",
        "Output",
        "输出",
        "打印",
        "SpeedUp",
        "二倍速",
        "BulletTime",
        "子弹时间",
        "SkillUsage",
        "技能用法",
        "SkillDaemon",
        "摆完挂机",
        "MoveCamera",
        "移动镜头",
        "DrawCard",
        "抽卡",
        "CheckIfStartOver",
        "检查是否重开",
        "ResetStopwatch",
        "重置全局计时器",
        "Click",
        "点击",
        "Swipe",
        "滑动",
        "SetUnitLocation",
        "设置单位坐标",
    ];
    json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema","title":"Arknights PlanDocument","type":"object",
        "properties":{
            "schema_version":{"type":"integer","minimum":0,"maximum":4294967295_u32,"default":1},
            "stage_name":string,
            "doc":{"type":"object","properties":{"title":string,"details":string}},
            "plan":{"type":"object","properties":{
                "mode":{"type":"string","default":"frame_exact"},"speed_policy":{"type":"string","default":"1x"},
                "after_last_action":{"type":"string","default":"pause"},"cost_recovery_required":{"type":"number","default":1},
                "ui_scaler_hint":{"type":["number","null"]},"assumptions":{"type":"object"},
                "deferred_targets":{"type":"array","items":{"type":"string"}}
            }},
            "opers":{"type":"array","items":{"type":"object","required":["name"],"properties":{
                "name":{"type":"string"},"skill":byte,"skill_usage":byte
            }}},
            "actions":{"type":"array","items":{"$ref":"#/$defs/action"}}
        },
        "$defs":{
            "action":{"type":"object","properties":{
                "id":string,"type":{"enum":actions,"default":"Deploy"},"frame":uint,"name":string,"doc":string,
                "location":{"type":["array","null"],"minItems":2,"maxItems":2,"items":{"type":"integer","minimum":-2147483648_i64,"maximum":2147483647}},
                "direction":{"type":["string","null"],"pattern":"^([Uu][Pp]|[Dd][Oo][Ww][Nn]|[Ll][Ee][Ff][Tt]|[Rr][Ii][Gg][Hh][Tt]|[Nn][Oo][Nn][Ee]|上|下|左|右|无)$"},
                "expect":{"type":["object","null"],"properties":{"battle_state":string}},
                "costs":signed,"kills":optional_uint,"cost_changes":signed,"pre_delay":optional_uint,
                "trigger":{"oneOf":[
                    {"type":"object","required":["kind","frame"],"properties":{"kind":{"const":"frame"},"frame":uint}},
                    {"type":"object","required":["kind"],"properties":{"kind":{"const":"condition"},"min_cost":signed,"min_kills":optional_uint,"cost_changes":signed,"after_ms":optional_uint}}
                ]}
            }}
        }
    })
}
