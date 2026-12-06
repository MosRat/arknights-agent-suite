mod common;
use arknights_observe::analysis::scanner::BattleState::*;
use arknights_plan::Direction;
use arknights_runtime::*;
use common::*;

#[test]
fn practice_preview_uses_the_rehearsal_button_and_never_sends_input() {
    use arknights_frame_ops::{Point, Step};
    let mut o = paused(1, 14);
    o.frame.width = 2560;
    o.frame.height = 1440;
    let mut bgra = vec![0; 2560 * 1440 * 4];
    for (x, y, bgr) in [(1031, 115, [3, 4, 92]), (1401, 121, [7, 10, 103])] {
        let offset = ((1439 - y) * 2560 + x) * 4;
        bgra[offset..offset + 3].copy_from_slice(&bgr);
    }
    o.frame.pixels = bgra.into();
    let m = Mock::new(o, vec![]);
    let mut s = AgentSession::new(
        m.clone(),
        m.clone(),
        "main_01-07",
        board(),
        SessionConfig {
            ui_scaler: 0.,
            ..Default::default()
        },
    );
    let rev = s.observe_state().unwrap().state_rev;
    let receipt = s
        .stage_restart(
            &RestartConfig {
                cn_1_7_practice: true,
                ..Default::default()
            },
            rev,
            true,
        )
        .unwrap();
    assert_eq!(
        receipt.planned_steps.unwrap(),
        [
            (115, 91),
            (1920, 1108),
            (1280, 1320),
            (1280, 1320),
            (1266, 472),
            (1980, 1320),
            (2104, 980)
        ]
        .map(|(x, y)| Step::MouseClick(Point { x, y }))
    );
    assert!(m.log().inputs.is_empty());
    assert_eq!(m.log().resets, 0);
}

#[test]
fn practice_route_rejects_unverified_stage_and_layout_before_any_input() {
    let m = Mock::new(paused(1, 14), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let config = RestartConfig {
        cn_1_7_practice: true,
        ..Default::default()
    };
    for dry in [true, false] {
        assert!(matches!(
            s.stage_restart(&config, rev, dry),
            Err(RuntimeError::PreBarrierFailed { .. })
        ));
    }
    assert!(m.log().inputs.is_empty());
    assert_eq!(m.log().resets, 0);
}

#[test]
fn default_clicks_land_inside_the_observed_cn_dialog_and_squad_buttons() {
    use arknights_frame_ops::{Point, Step};
    let m = Mock::new(paused(1, 9), vec![]);
    let mut s = AgentSession::new(
        m.clone(),
        m,
        "test",
        board(),
        SessionConfig {
            ui_scaler: 0.0,
            ..Default::default()
        },
    );
    let rev = s.observe_state().unwrap().state_rev;
    let steps = s
        .stage_restart(&RestartConfig::default(), rev, true)
        .unwrap()
        .planned_steps
        .unwrap();
    // Bounding boxes measured on a 2560x1440 client, downscaled to the mock's 320x180.
    assert!(matches!(
        steps.as_slice(),
        [
            Step::MouseClick(Point {
                x: 6..=24,
                y: 5..=18
            }),
            Step::MouseClick(Point {
                x: 183..=291,
                y: 131..=146
            }),
            Step::MouseClick(Point {
                x: 253..=280,
                y: 107..=149
            })
        ]
    ));
}

#[test]
fn restart_requires_departure_and_fresh_trusted_pause_before_clearing_trace() {
    let m = Mock::new(
        paused(1, 9),
        vec![
            paused(2, 9),
            obs(3, 9, NotInBattle),
            obs(4, 9, BeforeOrAfterBattle),
            obs(5, 0, BattleBegin),
            blocked(paused(6, 0)),
            paused(7, 0),
        ],
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let rev = s
        .deploy(DeployTarget::Slot(0), TILE, Direction::Up, rev, false)
        .unwrap()
        .state_rev;
    let metadata = serde_json::to_value(s.trace()).unwrap();
    let receipt = s
        .stage_restart(&RestartConfig::default(), rev, false)
        .unwrap();
    assert_eq!(receipt.confirmed_frame, 0);
    assert_eq!(s.observe_state().unwrap().sample.frame_id, 7);
    let after = serde_json::to_value(s.trace()).unwrap();
    for key in ["stage_name", "plan", "opers"] {
        assert_eq!(metadata[key], after[key]);
    }
    assert!(s.trace().entries.is_empty() && s.roster().deployed().is_empty());
    assert_eq!(m.log().inputs.len(), 4);
    assert_eq!(m.log().resets, 1);
}

#[test]
fn preview_and_stale_restart_send_no_input() {
    let m = Mock::new(paused(1, 8), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let config = RestartConfig::default();
    let r = s.stage_restart(&config, rev, true).unwrap();
    assert_eq!(r.planned_steps.unwrap().len(), 3);
    assert_eq!(r.state_rev, rev);
    assert!(matches!(
        s.stage_restart(&config, rev - 1, false),
        Err(RuntimeError::StaleState { .. })
    ));
    assert!(m.log().inputs.is_empty());
    assert_eq!(m.log().resets, 0);
}

#[test]
fn abort_during_menu_wait_prevents_confirmation() {
    let m = Mock::new(paused(1, 8), vec![obs(2, 8, NotInBattle)]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    m.abort_on_wait(s.abort_signal());
    assert!(matches!(
        s.stage_restart(&RestartConfig::default(), rev, false),
        Err(RuntimeError::Aborted)
    ));
    assert_eq!(m.log().inputs.len(), 1);
    assert_eq!(m.log().resets, 0);
}

#[test]
fn leaving_without_waiting_for_pause_skips_reset_and_requires_a_changed_screen() {
    let m = Mock::new(
        paused(1, 7),
        vec![
            obs(2, 7, NotInBattle),
            obs(3, 7, NotInBattle),
            obs(4, 7, BeforeOrAfterBattle),
        ],
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let config = RestartConfig {
        wait_start_pause: false,
        timeout: TIME,
        ..Default::default()
    };
    let receipt = s.stage_restart(&config, rev, false).unwrap();
    assert_eq!(receipt.confirmed_frame, 7);
    assert_eq!(m.log().resets, 0);
    assert_eq!(
        m.log().inputs.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [1, 2, 4]
    );
}

#[test]
fn incomplete_restart_preserves_previous_trace_and_roster() {
    let m = Mock::new(
        paused(1, 9),
        vec![paused(2, 9), obs(3, 9, NotInBattle), obs(4, 9, NotInBattle)],
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let rev = s
        .deploy(DeployTarget::Slot(0), TILE, Direction::Up, rev, false)
        .unwrap()
        .state_rev;
    let config = RestartConfig {
        timeout: TIME,
        ..Default::default()
    };
    assert!(matches!(
        s.stage_restart(&config, rev, false),
        Err(RuntimeError::Timeout {
            operation: "leave battle",
            ..
        })
    ));
    assert_eq!(s.trace().entries.len(), 1);
    assert_eq!(s.roster().deployed().len(), 1);
    assert_eq!(m.log().inputs.len(), 3);
    assert_eq!(m.log().resets, 0);
}
