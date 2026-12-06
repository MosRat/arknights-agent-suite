mod common;
use arknights_observe::analysis::scanner::BattleState::*;
use arknights_runtime::{RuntimeError, barrier::ensure_paused_barrier};
use common::*;

#[test]
fn pre_barrier_checks_trust_state_and_expected_frame() {
    for (o, frame) in [
        (obs(1, 7, OneXRunning), 7),
        (paused(2, 8), 7),
        (blocked(paused(3, 7)), 7),
    ] {
        assert!(matches!(
            ensure_paused_barrier(&o.sample, Some(frame)),
            Err(RuntimeError::PreBarrierFailed { .. })
        ));
    }
    ensure_paused_barrier(&paused(1, 7).sample, Some(7)).unwrap();
}
#[test]
fn paused_transaction_waits_through_transitions_and_requires_fresh_trusted_frame() {
    let m = Mock::new(
        paused(10, 7),
        vec![
            paused(10, 7),
            obs(11, 7, PointTwoXPaused),
            obs(12, 7, DeployingOperator),
            obs(13, 7, AdjustingOperatorFacing),
            blocked(paused(14, 7)),
            paused(15, 7),
        ],
    );
    assert_eq!(
        m.controller()
            .confirm_paused_action(10, 7, TIME)
            .unwrap()
            .sample
            .frame_id,
        15
    );
    assert_eq!(m.log().waits, [10, 10, 11, 12, 13, 14]);
}
#[test]
fn paused_transaction_rejects_each_running_state_and_wrong_frame_immediately() {
    for event in [
        obs(2, 7, OneXRunning),
        obs(2, 7, TwoXRunning),
        obs(2, 7, PointTwoXRunning),
        obs(2, 8, DeployingOperator),
        paused(2, 9),
        obs(2, 7, NotInBattle),
    ] {
        let m = Mock::new(paused(1, 7), vec![event, paused(3, 7)]);
        assert!(matches!(
            m.controller().confirm_paused_action(1, 7, TIME),
            Err(RuntimeError::ConfirmationFailed { .. })
        ));
        assert_eq!(m.log().waits, [1]);
    }
}
#[test]
fn paused_acknowledgement_waits_for_the_effect_of_the_last_input() {
    let mut early = paused(2, 785);
    early.sample.capture_timestamp_ns = 114_000_000;
    let m = Mock::new(paused(1, 785), vec![early, obs(3, 788, OneXRunning)]);
    assert!(matches!(
        m.controller().confirm_paused_action(1, 785, TIME),
        Err(RuntimeError::ConfirmationFailed { frame: 788, .. })
    ));
}

#[test]
fn observed_running_pulse_accepts_first_trusted_pause() {
    let m = Mock::new(
        paused(1, 7),
        vec![obs(2, 7, OneXRunning), blocked(paused(3, 8)), paused(4, 8)],
    );
    assert_eq!(
        m.controller()
            .confirm_step_pulse(1, TIME)
            .unwrap()
            .sample
            .frame_id,
        4
    );
}
#[test]
fn unsampled_pulse_needs_consecutive_distinct_stable_pauses() {
    let m = Mock::new(
        paused(1, 7),
        vec![
            paused(2, 7),
            paused(2, 7),
            paused(3, 8),
            blocked(paused(4, 8)),
            paused(5, 8),
            obs(6, 8, PointTwoXPaused),
            paused(7, 8),
            paused(8, 8),
        ],
    );
    assert_eq!(
        m.controller()
            .confirm_step_pulse(1, TIME)
            .unwrap()
            .sample
            .frame_id,
        8
    );
    assert_eq!(m.log().waits, [1, 2, 2, 3, 4, 5, 6, 7]);
}
#[test]
fn resume_filters_backlog_without_resending_input() {
    let m = Mock::new(
        paused(1, 9),
        vec![
            paused(2, 9),
            obs(3, 9, PointTwoXPaused),
            blocked(obs(4, 10, OneXRunning)),
            obs(5, 11, OneXRunning),
        ],
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    assert_eq!(s.resume(rev, false).unwrap().confirmed_frame, 11);
    assert_eq!(m.log().inputs.len(), 1);
}
#[test]
fn runtime_pause_budget_counts_elapsed_frames() {
    let m = Mock::new(
        obs(1, 4, OneXRunning),
        vec![
            obs(40, 4, OneXRunning),
            obs(90, 4, OneXRunning),
            paused(190, 5),
        ],
    );
    assert_eq!(
        m.controller()
            .confirm_runtime_pause(1, 4, 1, TIME)
            .unwrap()
            .sample
            .frame_id,
        190
    );
    let m = Mock::new(obs(1, 4, OneXRunning), vec![paused(2, 8)]);
    assert!(matches!(
        m.controller().confirm_runtime_pause(1, 4, 3, TIME),
        Err(RuntimeError::ConfirmationFailed { frame: 8, .. })
    ));
}
#[test]
fn transitions_without_confirmation_time_out_at_last_watermark() {
    let m = Mock::new(paused(4, 0), vec![obs(5, 0, DeployingOperator)]);
    assert!(matches!(
        m.controller().confirm_paused_action(4, 0, TIME),
        Err(RuntimeError::Timeout { watermark: 5, .. })
    ));
}
