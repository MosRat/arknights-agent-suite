mod common;
use arknights_frame_ops::{Action, FrameAdvance};
use arknights_observe::analysis::scanner::BattleState::*;
use arknights_runtime::{RuntimeError, StepperConfig};
use common::*;
#[test]
fn stationary_target_requires_paused_and_sends_nothing() {
    let config = StepperConfig::default();
    let m = Mock::new(paused(1, 10), vec![]);
    assert_eq!(
        m.controller()
            .advance_to_frame(10, &config)
            .unwrap()
            .sample
            .elapsed_frames,
        10
    );
    assert!(m.log().inputs.is_empty());
    m.publish(obs(2, 10, OneXRunning));
    assert!(matches!(
        m.controller().advance_to_frame(10, &config),
        Err(RuntimeError::PreBarrierFailed { .. })
    ));
}
#[test]
fn short_distance_pulses_until_exact_frame() {
    let m = Mock::new(
        paused(10, 4),
        vec![
            paused(11, 5),
            paused(12, 5),
            obs(13, 5, OneXRunning),
            paused(14, 6),
        ],
    );
    let result = m
        .controller()
        .advance_to_frame(6, &Default::default())
        .unwrap();
    assert_eq!(result.sample.frame_id, 14);
    assert_eq!(
        m.log().inputs,
        [
            (10, Action::Advance(FrameAdvance::Ms33)),
            (12, Action::Advance(FrameAdvance::Ms33))
        ]
    );
}
#[test]
fn long_run_brakes_at_lead_margin_then_steps() {
    let m = Mock::new(
        paused(1, 0),
        vec![
            paused(2, 0),
            obs(3, 1, OneXRunning),
            obs(4, 5, OneXRunning),
            obs(5, 6, OneXRunning),
            obs(6, 7, OneXRunning),
            paused(7, 9),
            paused(8, 10),
            paused(9, 10),
        ],
    );
    let o = m
        .controller()
        .advance_to_frame(10, &Default::default())
        .unwrap();
    assert_eq!(o.sample.elapsed_frames, 10);
    assert_eq!(
        m.log().inputs,
        [
            (1, Action::ReleasePause),
            (5, Action::ReleasePause),
            (7, Action::Advance(FrameAdvance::Ms33))
        ]
    );
}
#[test]
fn overshoot_before_dispatch_after_pulse_and_after_braking() {
    for (m, target, actual, n) in [
        (Mock::new(paused(1, 8), vec![]), 7, 8, 0),
        (
            Mock::new(paused(1, 8), vec![paused(2, 10), paused(3, 10)]),
            9,
            10,
            1,
        ),
        (
            Mock::new(paused(1, 0), vec![obs(2, 6, OneXRunning), paused(3, 11)]),
            10,
            11,
            2,
        ),
    ] {
        assert!(
            matches!(m.controller().advance_to_frame(target,&Default::default()),Err(RuntimeError::FrameOvershoot{target:t,actual:a}) if (t,a)==(target,actual))
        );
        assert_eq!(m.log().inputs.len(), n);
    }
}
#[test]
fn attempt_limit_prevents_unbounded_no_progress() {
    let mut settled = paused(3, 3);
    settled.sample.capture_timestamp_ns = 500_000_000;
    let m = Mock::new(paused(1, 3), vec![paused(2, 3), settled]);
    let config = StepperConfig {
        max_step_attempts: 1,
        ..Default::default()
    };
    assert!(matches!(
        m.controller().advance_to_frame(4, &config),
        Err(RuntimeError::ConfirmationFailed { .. })
    ));
    assert_eq!(m.log().inputs.len(), 1);
}

#[test]
fn old_paused_captures_after_dispatch_do_not_trigger_a_second_pulse() {
    let mut early = paused(2, 11);
    early.sample.capture_timestamp_ns = 115_000_000;
    let mut queued = paused(3, 11);
    queued.sample.capture_timestamp_ns = 132_000_000;
    let m = Mock::new(
        paused(1, 11),
        vec![early, queued, obs(4, 11, OneXRunning), paused(5, 12)],
    );
    let result = m
        .controller()
        .advance_to_frame(12, &Default::default())
        .unwrap();
    assert_eq!(result.sample.elapsed_frames, 12);
    assert_eq!(m.log().inputs.len(), 1);
}

#[test]
fn first_trusted_overshooting_sample_stops_strict_step_immediately() {
    let m = Mock::new(paused(1, 5), vec![obs(2, 7, OneXRunning)]);
    assert!(matches!(
        m.controller().advance_to_frame(6, &Default::default()),
        Err(RuntimeError::FrameOvershoot {
            target: 6,
            actual: 7
        })
    ));
    assert_eq!(m.log().waits, [1]);
}
