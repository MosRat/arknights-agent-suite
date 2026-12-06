mod common;
use arknights_observe::analysis::scanner::BattleState::*;
use arknights_plan::{Outcome, ReplayStatus};
use arknights_runtime::*;
use common::*;
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
#[test]
fn full_run_confirms_the_compiled_order_and_reports_host_timing() {
    let m = Mock::new(
        paused(1, 0),
        vec![
            paused(2, 1),
            paused(3, 1),
            paused(4, 1),
            obs(5, 1, OneXRunning),
            paused(6, 2),
            paused(7, 2),
            paused(8, 2),
        ],
    );
    let mut s = m.session();
    let report = ReplayRunner::new(&mut s)
        .run(&plan(ACTIONS), Default::default())
        .unwrap();
    assert!(
        matches!(report.outcome, Outcome::Completed),
        "{:?}",
        report.failure_context
    );
    assert_eq!((report.start_frame, report.end_frame), (0, 2));
    assert_eq!(report.action_results.len(), 5);
    assert!(
        report
            .action_results
            .iter()
            .all(|r| matches!(r.status, ReplayStatus::Confirmed)
                && r.confirmed_frame == Some(r.target_frame)
                && r.drift_frames == Some(0))
    );
    assert_eq!(report.action_results[0].max_wait_overrun_us, 17);
    assert_eq!(m.log().costs, [2.]);
    assert_eq!(
        s.export_plan(Default::default())
            .plan
            .cost_recovery_required,
        2.
    );
}
#[test]
fn continuation_reconstructs_prefix_including_retreats_and_same_frame_actions() {
    let p = plan(
        r#"[
        {"type":"Deploy","frame":0,"name":"B","location":[1,1],"direction":"Down"},
        {"type":"Retreat","frame":1,"name":"B","location":[1,1]},
        {"type":"Deploy","frame":1,"name":"A","location":[1,1],"direction":"Left"},
        {"type":"Output","frame":1},{"type":"Skill","frame":3,"name":"A"}]"#,
    );
    let m = Mock::new(paused(10, 3), vec![paused(11, 3)]);
    let mut s = m.session();
    let report = ReplayRunner::new(&mut s)
        .run(
            &p,
            ReplayOptions {
                start_from_frame: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(report.outcome, Outcome::Completed));
    assert!(
        report.action_results[..4]
            .iter()
            .all(|r| matches!(r.status, ReplayStatus::SkippedByContinuation))
    );
    assert_eq!(s.roster().deployed().len(), 1);
    assert_eq!(s.roster().occupant(TILE), Some("A"));
    assert_eq!(m.log().inputs.len(), 1);
}
#[test]
fn continuation_outside_interval_fails_even_when_drift_is_allowed() {
    for frame in [0, 3] {
        let m = Mock::new(paused(5, frame), vec![]);
        let mut s = m.session();
        let report = ReplayRunner::new(&mut s)
            .run(
                &plan(ACTIONS),
                ReplayOptions {
                    start_from_frame: Some(1),
                    allow_frame_drift: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(matches!(report.outcome, Outcome::Failed));
        assert!(
            report.failure_context.unwrap().snapshot["error"]
                .as_str()
                .unwrap()
                .contains("continuation interval")
        );
        assert!(s.roster().deployed().is_empty() && m.log().inputs.is_empty());
    }
}
#[test]
fn failure_preserves_confirmations_history_and_annotated_png() {
    let dir = std::env::temp_dir().join(format!(
        "runtime-replay-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let m = Mock::new(
        paused(4, 0),
        vec![
            paused(5, 1),
            paused(6, 1),
            paused(7, 1),
            paused(8, 2),
            paused(9, 2),
            obs(10, 3, OneXRunning),
        ],
    );
    let mut s = m.session();
    let report = ReplayRunner::new(&mut s)
        .run(
            &plan(ACTIONS),
            ReplayOptions {
                failure_screenshot_dir: Some(dir.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(report.outcome, Outcome::Failed));
    assert_eq!(report.action_results.len(), 2);
    assert!(matches!(
        report.action_results[0].status,
        ReplayStatus::Confirmed
    ));
    assert!(matches!(
        report.action_results[1].status,
        ReplayStatus::Failed
    ));
    assert!(report.action_results[1].error.is_some());
    let context = report.failure_context.unwrap();
    assert_eq!(context.snapshot["sample"]["frame_id"], 10);
    assert_eq!(context.recent_samples.first().unwrap()["frame_id"], 4);
    assert_eq!(context.recent_samples.last().unwrap()["frame_id"], 10);
    let path = context.screenshot_path.unwrap();
    let (_, grid) = s
        .observe_screen(arknights_observe::projection::ViewMode::Normal, true, None)
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), grid);
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn abort_before_or_during_wait_returns_report_without_further_inputs() {
    for immediate in [false, true] {
        let m = Mock::new(paused(1, 0), vec![paused(2, 1)]);
        let mut s = m.session();
        if immediate {
            s.abort_signal().abort();
        } else {
            m.abort_on_wait(s.abort_signal());
        }
        let report = ReplayRunner::new(&mut s)
            .run(&plan(ACTIONS), Default::default())
            .unwrap();
        assert!(matches!(report.outcome, Outcome::Aborted));
        assert!(report.failure_context.is_some());
        assert_eq!(m.log().inputs.len(), usize::from(!immediate));
    }
}
#[test]
fn dry_run_uses_shadow_roster_without_fake_confirmations() {
    let m = Mock::new(paused(1, 0), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let report = ReplayRunner::new(&mut s)
        .run(
            &plan(ACTIONS),
            ReplayOptions {
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        matches!(report.outcome, Outcome::Completed),
        "{:?}",
        report.failure_context
    );
    assert!(
        report
            .action_results
            .iter()
            .all(|r| matches!(r.status, ReplayStatus::Planned) && r.confirmed_frame.is_none())
    );
    assert!(
        s.roster().deployed().is_empty()
            && s.trace().entries.is_empty()
            && m.log().inputs.is_empty()
    );
    assert_eq!(s.observe_state().unwrap().state_rev, rev);
}
#[test]
fn exact_replay_rejects_overshoot_and_optional_drift_reports_it() {
    let doc = plan(r#"[{"type":"Output","frame":1}]"#);
    for allow in [false, true] {
        let m = Mock::new(paused(1, 0), vec![paused(2, 2), paused(3, 2)]);
        let mut s = m.session();
        let report = ReplayRunner::new(&mut s)
            .run(
                &doc,
                ReplayOptions {
                    allow_frame_drift: allow,
                    ..Default::default()
                },
            )
            .unwrap();
        if allow {
            assert!(matches!(report.outcome, Outcome::CompletedWithDrift));
        } else {
            assert!(matches!(report.outcome, Outcome::Failed));
        }
        assert_eq!(report.action_results[0].drift_frames, Some(1));
    }
}
#[test]
fn failed_assert_keeps_prior_output() {
    let doc = plan(
        r#"[{"type":"Output","frame":0},{"type":"Assert","frame":0,"expect":{"battle_state":"1x_running"}}]"#,
    );
    let m = Mock::new(paused(1, 0), vec![]);
    let report = ReplayRunner::new(&mut m.session())
        .run(&doc, Default::default())
        .unwrap();
    assert!(matches!(report.outcome, Outcome::Failed));
    assert_eq!(report.action_results[0].confirmed_frame, Some(0));
    assert!(
        report.action_results[1]
            .error
            .as_deref()
            .unwrap()
            .contains("1x_running")
    );
    assert!(m.log().inputs.is_empty());
}

#[test]
fn drift_permission_still_requires_pulse_settling_evidence() {
    let m = Mock::new(paused(1, 0), vec![paused(2, 2)]);
    let mut s = m.session();
    let r = ReplayRunner::new(&mut s)
        .run(
            &plan(r#"[{"type":"Output","frame":1}]"#),
            ReplayOptions {
                allow_frame_drift: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(matches!(r.outcome, Outcome::Failed));
    assert!(
        r.action_results[0]
            .error
            .as_deref()
            .unwrap()
            .contains("step pulse timed out")
    );
}
