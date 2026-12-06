mod common;
use arknights_frame_ops::{Action, Point};
use arknights_observe::analysis::scanner::BattleState::*;
use arknights_runtime::*;
use common::*;
use std::time::{Duration, Instant};

fn unscoped(mock: &Mock) -> AgentSession<Mock, Mock> {
    AgentSession::new_unscoped(
        mock.clone(),
        mock.clone(),
        SessionConfig {
            slot_count: 2,
            ..Default::default()
        },
    )
}

#[test]
fn load_and_switch_metadata_without_resetting_clock() {
    let mock = Mock::new(paused(1, 42), vec![]);
    let mut s = unscoped(&mock);
    assert!(s.stage_opt().is_none() && s.trace().stage_name.is_empty());
    let rev = s.observe_state().unwrap().state_rev;
    for result in [
        s.deploy(
            DeployTarget::Slot(0),
            TILE,
            arknights_plan::Direction::Left,
            rev,
            true,
        ),
        s.skill(UnitTarget::Tile(TILE), rev, true),
        s.retreat(UnitTarget::Name("A".into()), rev, true),
    ] {
        assert!(
            matches!(result, Err(RuntimeError::UnresolvedTarget(msg)) if msg == "no stage loaded; call session_set_stage first")
        );
    }
    assert!(matches!(
        ReplayRunner::new(&mut s).run(&plan(ACTIONS), Default::default()),
        Err(RuntimeError::UnresolvedTarget(_))
    ));
    s.pause(rev, true).unwrap();
    s.resume(rev, true).unwrap();
    s.toggle_speed(rev, true).unwrap();
    for (n, id) in ["test", "other"].into_iter().enumerate() {
        s.set_stage(id, board());
        assert_eq!(s.state_rev(), rev + 1 + n as u64);
        assert_eq!(s.trace().stage_name, id);
        assert_eq!(s.stage_opt().unwrap().map.width, 3);
    }
    assert_eq!(s.observe_state().unwrap().sample.elapsed_frames, 42);
    assert_eq!(mock.log().resets, 0);
}
#[test]
fn ui_click_uses_client_extents_and_waits_for_settled_fresh_sample() {
    let m = Mock::new(
        obs(1, 0, NotInBattle),
        (2..=4).map(|id| obs(id, 0, NotInBattle)).collect(),
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    for (coords, pixel) in [
        (ClickCoords::Normalized(1., 0.), (319, 0)),
        (ClickCoords::Pixels(2, 179), (2, 179)),
    ] {
        let preview = s.ui_click(UiClickOptions::new(coords), rev, true).unwrap();
        assert_eq!(preview.target_pixel, Some(pixel));
        assert_eq!(preview.planned_steps.unwrap().len(), 1);
    }
    for coords in [
        ClickCoords::Normalized(f64::NAN, 0.),
        ClickCoords::Normalized(0., 1.1),
        ClickCoords::Pixels(320, 0),
    ] {
        assert!(s.ui_click(UiClickOptions::new(coords), rev, false).is_err());
    }
    assert!(m.log().inputs.is_empty());
    let opts = UiClickOptions::new(ClickCoords::Normalized(0.5, 0.5));
    // This session's confirmation timeout is TIME, shorter than the settle interval.
    assert!(Duration::from_millis(opts.settle_ms) > TIME);
    let began = Instant::now();
    let receipt = s.ui_click(opts, rev, false).unwrap();
    assert!(began.elapsed() >= Duration::from_millis(opts.settle_ms));
    assert_eq!(receipt.target_pixel, Some((160, 90)));
    assert_eq!(m.log().waits, [1]);
    assert!(receipt.state_rev > rev);
    assert!(matches!(
        s.ui_click(opts, rev, false),
        Err(RuntimeError::StaleState { .. })
    ));
    assert_eq!(m.log().inputs.len(), 1);
}
#[test]
fn ui_click_can_abort_during_a_long_settle() {
    let m = Mock::new(obs(1, 0, NotInBattle), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let abort = s.abort_signal();
    let click = std::thread::spawn(move || {
        let mut opts = UiClickOptions::new(ClickCoords::Pixels(4, 9));
        opts.settle_ms = 5000;
        s.ui_click(opts, rev, false)
    });
    let start = Instant::now();
    while m.log().inputs.is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "click was never dispatched"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let signalled = Instant::now();
    abort.abort();
    assert!(matches!(click.join().unwrap(), Err(RuntimeError::Aborted)));
    assert!(signalled.elapsed() < Duration::from_secs(1));
    assert!(m.log().waits.is_empty());
}

#[test]
fn ui_click_checks_battle_and_obstruction_even_with_override() {
    for state in [OneXPaused, AdjustingOperatorFacing] {
        let m = Mock::new(obs(1, 0, state), vec![obs(2, 0, state)]);
        let mut s = unscoped(&m);
        let rev = s.observe_state().unwrap().state_rev;
        let mut opts = UiClickOptions::new(ClickCoords::Pixels(4, 9));
        assert!(matches!(
            s.ui_click(opts, rev, false),
            Err(RuntimeError::PreBarrierFailed { .. })
        ));
        opts.allow_in_battle = true;
        opts.settle_ms = 0;
        s.ui_click(opts, rev, false).unwrap();
        m.publish(blocked(obs(3, 0, state)));
        let rev = s.observe_state().unwrap().state_rev;
        assert!(matches!(
            s.ui_click(opts, rev, false),
            Err(RuntimeError::PreBarrierFailed { .. })
        ));
        assert_eq!(m.log().inputs.len(), 1);
    }
}
#[test]
fn enter_resets_then_waits_for_active_battle_and_optionally_pauses() {
    for pause_on_start in [true, false] {
        let m = Mock::new(
            obs(1, 100, NotInBattle),
            vec![
                obs(2, 0, BattleBegin),
                obs(3, 1, TwoXRunning),
                obs(4, 2, TwoXPaused),
                paused(5, 2),
            ],
        );
        let mut s = unscoped(&m);
        let rev = s.observe_state().unwrap().state_rev;
        let c = EnterConfig {
            pause_on_start,
            ..Default::default()
        };
        let preview = s.stage_enter(&c, rev, true).unwrap();
        assert_eq!(preview.target_pixel, Some((262, 122)));
        assert!(preview.dry_run && m.log().inputs.is_empty());
        assert_eq!(m.log().resets, 0);
        let receipt = s.stage_enter(&c, rev, false).unwrap();
        assert_eq!(m.log().resets, 1);
        let mut expected = vec![(1, Action::UiClick(Point { x: 262, y: 122 }))];
        let final_state = if pause_on_start {
            expected.extend([(3, Action::ReleasePause), (4, Action::ToggleSpeed)]);
            OneXPaused
        } else {
            TwoXRunning
        };
        assert_eq!(m.log().inputs, expected);
        assert_eq!(s.observe_state().unwrap().sample.battle_state, final_state);
        assert!(matches!(
            s.stage_enter(&c, receipt.state_rev, false),
            Err(RuntimeError::PreBarrierFailed { .. })
        ));
    }
}
#[test]
fn enter_and_click_honor_abort_and_timeout() {
    let m = Mock::new(obs(1, 0, BeforeOrAfterBattle), vec![]);
    let mut s = unscoped(&m);
    let rev = s.observe_state().unwrap().state_rev;
    let c = EnterConfig {
        timeout: std::time::Duration::ZERO,
        ..Default::default()
    };
    assert!(matches!(
        s.stage_enter(&c, rev, false),
        Err(RuntimeError::Timeout { .. })
    ));
    assert!(m.log().inputs.is_empty());
    m.abort_on_wait(s.abort_signal());
    assert!(matches!(
        s.stage_enter(&Default::default(), rev, false),
        Err(RuntimeError::Aborted)
    ));
    assert!(matches!(
        s.ui_click(UiClickOptions::new(ClickCoords::Pixels(0, 0)), rev, true),
        Err(RuntimeError::Aborted)
    ));
    assert_eq!(m.log().inputs.len(), 1);
}
