use arknights_mcp::hud::*;
use serde_json::json;
use std::time::{Duration, UNIX_EPOCH};

fn attached(rev: u64) -> HudEvent {
    HudEvent::Attached {
        pid: Some(7),
        hwnd: Some(8),
        stage_id: None,
        read_only: true,
        state_rev: rev,
    }
}
fn start(seq: u64) -> HudEvent {
    HudEvent::CallStarted {
        seq,
        time_label: "12:34:56".into(),
        tool: "battle_deploy".into(),
        summary: "琴柳 -> [2,3] Right".into(),
    }
}
fn finish(seq: u64, outcome: CallOutcome) -> HudEvent {
    HudEvent::CallFinished {
        seq,
        elapsed_ms: 12,
        outcome,
        detail: "F637 r7".into(),
    }
}
#[test]
fn session_updates_and_replaces_running_entries_in_place() {
    let mut s = HudState::default();
    s.apply(HudEvent::ServerConfigured {
        transport: "http".into(),
        read_only: false,
        dry_run: true,
    });
    s.apply(attached(6));
    assert_eq!(
        (s.target_pid, s.target_hwnd, s.state_rev),
        (Some(7), Some(8), Some(6))
    );
    assert!(s.read_only && s.dry_run && s.transport == "http");
    for (i, outcome) in [
        CallOutcome::Ok,
        CallOutcome::DryRun,
        CallOutcome::Error("StaleState".into()),
        CallOutcome::Aborted,
    ]
    .into_iter()
    .enumerate()
    {
        s.apply(start(i as u64));
        assert_eq!(s.entries[i].state, EntryState::Running);
        s.apply(finish(i as u64, outcome.clone()));
        assert_eq!(s.entries.len(), i + 1);
        assert_eq!(
            s.entries[i].state,
            EntryState::Finished {
                elapsed_ms: 12,
                outcome,
                detail: "F637 r7".into()
            }
        );
    }
    s.apply(HudEvent::StageChanged {
        stage_id: "main_01-07".into(),
        state_rev: 7,
    });
    s.apply(HudEvent::Snapshot {
        state_rev: None,
        frame: Some(637),
        battle_state: Some("1x_paused".into()),
    });
    s.apply(HudEvent::Snapshot {
        state_rev: Some(8),
        frame: None,
        battle_state: None,
    });
    assert_eq!(s.stage_id.as_deref(), Some("main_01-07"));
    assert_eq!(
        (s.frame, s.state_rev, s.battle_state.as_deref()),
        (Some(637), Some(8), Some("1x_paused"))
    );
    s.apply(HudEvent::Aborted {
        reason: Some("急停".into()),
    });
    assert!(s.aborted);
    assert_eq!(s.abort_reason.as_deref(), Some("急停"));
    s.apply(attached(1));
    assert!(!s.aborted && s.abort_reason.is_none());
    assert!(s.stage_id.is_none() && s.frame.is_none() && s.battle_state.is_none());
    assert_eq!(s.state_rev, Some(1));
}

#[test]
fn late_finishes_never_resurrect_evicted_calls() {
    let mut s = HudState::default();
    for seq in 0..12 {
        s.apply(start(seq));
    }
    for seq in (0..12).rev() {
        s.apply(finish(seq, CallOutcome::Ok));
    }
    assert_eq!(s.entries.len(), MAX_LOG_ENTRIES);
    assert_eq!(
        s.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
        (4..12).collect::<Vec<_>>()
    );
    assert!(
        s.entries
            .iter()
            .all(|e| matches!(e.state, EntryState::Finished { .. }))
    );
}

#[test]
fn tool_summaries_preserve_unicode_and_bound_inline_content() {
    for name in ["琴柳", "桃金娘"] {
        assert_eq!(
            summarize_call(
                "battle_deploy",
                &json!({"operator_name":name, "tile":[2,3], "direction":"Right", "dry_run":true})
            ),
            format!("{name} -> [2,3] Right (dry)")
        );
    }
    for (tool, args, summary) in [
        (
            "battle_deploy",
            json!({"slot_index":0,"tile":[2,3],"direction":"Right"}),
            "#0 -> [2,3] Right",
        ),
        ("battle_advance", json!({"to_frame":637}), "to F637"),
        ("battle_advance", json!({"delta_frames":1}), "+1F"),
        ("ui_click", json!({"point":[0.822,0.681]}), "[0.822,0.681]"),
        (
            "ui_click",
            json!({"coords":"pixels","point":[1280,720]}),
            "px [1280,720]",
        ),
        (
            "intel_coverage",
            json!({"stage_id":"1-7","operator":"Mountain"}),
            "Mountain",
        ),
        ("observe_screen", json!({}), "tile_grid"),
        ("observe_screen", json!({"overlay":"ui_grid"}), "ui_grid"),
        ("session_attach", json!({}), "unscoped"),
        (
            "session_set_stage",
            json!({"stage_id":"main_01-07"}),
            "main_01-07",
        ),
        (
            "plan_replay",
            json!({"plan_path":r"中文\演习.json"}),
            "演习.json",
        ),
        (
            "plan_replay",
            json!({"plan_json":"琴柳".repeat(10000)}),
            "inline",
        ),
    ] {
        assert_eq!(summarize_call(tool, &args), summary);
    }
    let long = "桃金娘".repeat(1500);
    let path = format!("{long}/{long}.json");
    for summary in [
        summarize_call("plan_replay", &json!({"plan_path":path})),
        extract_result_detail("observe_screen", &json!({"saved_path":path})),
        summarize_call("battle_skill", &json!({"operator_name":long})),
    ] {
        assert_eq!(summary, format!("{}…", "桃金娘".repeat(21)));
    }
    assert_eq!(
        extract_result_detail(
            "observe_screen",
            &json!({"confirmed_frame":637,"state_rev":7,"saved_path":"/拍摄/图.png","sample":{"battle_state":"1x_paused"}})
        ),
        "F637 r7 图.png 1x_paused"
    );
    assert_eq!(
        extract_result_detail("plan_replay", &json!({"outcome":"Completed"})),
        "Completed"
    );
}

#[test]
fn timestamp_uses_the_event_time_and_wraps_seconds() {
    let time = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let hms = format_local_hms(time);
    assert_eq!(hms.len(), 8);
    assert_eq!(&hms[2..3], ":");
    assert_eq!(&hms[5..6], ":");
    assert_ne!(hms, format_local_hms(time + Duration::from_secs(1)));
    assert_ne!(
        format_local_hms(UNIX_EPOCH),
        format_local_hms(UNIX_EPOCH - Duration::from_millis(500))
    );
}

#[test]
fn full_disconnected_and_disabled_receivers_are_lossy() {
    let (hud, rx) = HudHandle::channel();
    for seq in 0..512 {
        hud.emit(start(seq));
    }
    assert_eq!(rx.try_iter().count(), 128);
    let clone = hud.clone();
    clone.emit(start(513));
    assert_eq!(rx.try_recv().unwrap(), start(513));
    drop(rx);
    clone.emit(HudEvent::Shutdown);
    HudHandle::disabled().emit(HudEvent::Shutdown);
}
