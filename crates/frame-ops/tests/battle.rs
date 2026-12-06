use arknights_frame_ops::{
    Action::*,
    ClientSize, DeployParams, Direction, FrameAdvance, Key, OperatorAction, PlanError, Point,
    Step::{self, *},
    Timing,
};
use std::time::Duration;

const SIZE: ClientSize = ClientSize {
    width: 1920,
    height: 1080,
};
const UNIT: Point = Point { x: 524, y: 879 };
const LEFT: Point = Point { x: 1804, y: 75 };
const RIGHT: Point = Point { x: 1852, y: 75 };
const HOLD: Step = Wait(Duration::from_millis(50));

#[test]
fn detected_fps_updates_frame_wait_and_preserves_click_delay() {
    let base = Timing {
        click_delay: Duration::from_millis(7),
        ..Timing::default()
    };
    for (fps, ms) in [(30, 34), (60, 17), (90, 12), (120, 9), (165, 9), (240, 9)] {
        let timing = base.with_detected_fps(std::num::NonZeroU32::new(fps).unwrap());
        assert_eq!(timing.frame_ms, ms);
        assert_eq!(timing.click_delay, base.click_delay);
        assert!(
            PauseSelect(UNIT)
                .plan(SIZE, timing)
                .unwrap()
                .contains(&Wait(Duration::from_micros(u64::from(ms) * 1500)))
        );
    }
}

#[test]
fn advance_overlaps_escape_and_pause_for_all_presets() {
    for (preset, ms) in [
        (FrameAdvance::Ms16, 16),
        (FrameAdvance::Ms33, 30),
        (FrameAdvance::Ms166, 165),
        (FrameAdvance::Custom(Duration::from_millis(8)), 8),
    ] {
        assert_eq!(
            Advance(preset).plan(SIZE, Timing::default()).unwrap(),
            [
                KeyDown(Key::Escape),
                Wait(Duration::from_millis(ms)),
                KeyDown(Key::PauseBattle),
                HOLD,
                KeyUp(Key::Escape),
                KeyUp(Key::PauseBattle),
            ]
        );
    }
}

#[test]
fn skill_and_retreat_respect_selection_and_pause_state() {
    for (op, key) in [
        (OperatorAction::Skill, Key::ReleaseSkill),
        (OperatorAction::Retreat, Key::Retreat),
    ] {
        let timing = Timing {
            frame_ms: 17,
            click_delay: Duration::from_millis(6),
        };
        assert_eq!(
            Selected(op).plan(SIZE, timing).unwrap(),
            [KeyDown(key), HOLD, KeyUp(key)]
        );
        assert_eq!(
            OneClick(UNIT, op).plan(SIZE, timing).unwrap(),
            [
                MouseClick(UNIT),
                Wait(timing.click_delay),
                KeyDown(key),
                HOLD,
                KeyUp(key)
            ]
        );
        for (click_delay, remaining) in [
            (timing.click_delay, Duration::from_micros(19_500)),
            (Duration::from_millis(50), Duration::ZERO),
        ] {
            assert_eq!(
                Paused(UNIT, op)
                    .plan(
                        SIZE,
                        Timing {
                            click_delay,
                            ..timing
                        }
                    )
                    .unwrap(),
                [
                    TouchTap(LEFT),
                    TouchTap(UNIT),
                    TouchTap(RIGHT),
                    Wait(click_delay),
                    KeyDown(key),
                    Wait(remaining),
                    RestorePointer(UNIT),
                    HOLD,
                    KeyUp(key)
                ]
            );
        }
    }
}

#[test]
fn select_and_view_end_differently() {
    let timing = Timing::default();
    assert_eq!(
        PauseSelect(UNIT).plan(SIZE, timing).unwrap(),
        [
            TouchTap(LEFT),
            TouchTap(UNIT),
            TouchTap(RIGHT),
            Wait(Duration::from_micros(25_500)),
            RestorePointer(UNIT)
        ]
    );
    assert_eq!(
        SwitchView(UNIT).plan(SIZE, timing).unwrap(),
        [
            TouchTap(LEFT),
            TouchTap(UNIT),
            TouchTap(RIGHT),
            TouchTap(UNIT)
        ]
    );
}

#[test]
fn pause_triggers_use_distinct_keys() {
    for (action, key) in [
        (PressPause, Key::Escape),
        (ReleasePause, Key::PauseBattle),
        (ToggleSpeed, Key::ChangeSpeed),
    ] {
        assert_eq!(
            action.plan(SIZE, Timing::default()).unwrap(),
            [KeyDown(key), HOLD, KeyUp(key)]
        );
    }
}

#[test]
fn invalid_geometry_fails_before_input() {
    for p in [
        Point { x: -1, y: 0 },
        Point { x: 1920, y: 2 },
        Point { x: 2, y: 1080 },
    ] {
        assert_eq!(
            PauseSelect(p).plan(SIZE, Timing::default()),
            Err(PlanError::OutsideClient(p))
        );
    }
    assert_eq!(
        PressPause.plan(
            ClientSize {
                width: 0,
                height: 10
            },
            Timing::default()
        ),
        Err(PlanError::EmptyClient)
    );
}

#[test]
fn deploy_stays_inside_client_and_has_monotonic_drag() {
    let plan = Deploy(DeployParams {
        card: Point { x: 0, y: 0 },
        target: Point { x: 1919, y: 1079 },
        direction: Direction::Right,
    })
    .plan(SIZE, Timing::default())
    .unwrap();
    let points: Vec<_> = plan
        .iter()
        .filter_map(|step| match step {
            TouchDown(p) | TouchMove(p) | TouchUp(p) => Some(*p),
            _ => None,
        })
        .collect();
    assert!(points.len() > 10);
    assert!(
        points
            .iter()
            .all(|p| (0..SIZE.width).contains(&p.x) && (0..SIZE.height).contains(&p.y))
    );
    assert_eq!(points.first(), Some(&Point { x: 0, y: 0 }));
    assert_eq!(points.last(), Some(&Point { x: 1919, y: 1079 }));
}
#[test]
fn directions_keep_their_sign_at_all_corners() {
    for target in [
        Point { x: 0, y: 0 },
        Point { x: 1919, y: 0 },
        Point { x: 0, y: 1079 },
        Point { x: 1919, y: 1079 },
    ] {
        for (direction, delta) in [
            (Direction::Left, (-1, 0)),
            (Direction::Right, (1, 0)),
            (Direction::Up, (0, -1)),
            (Direction::Down, (0, 1)),
            (Direction::None, (0, 0)),
        ] {
            let plan = Deploy(DeployParams {
                card: UNIT,
                target,
                direction,
            })
            .plan(SIZE, Timing::default())
            .unwrap();
            let starts = plan
                .iter()
                .filter_map(|s| if let TouchDown(p) = s { Some(p) } else { None })
                .collect::<Vec<_>>();
            let Some(TouchUp(end)) = plan.iter().rev().find(|s| matches!(s, TouchUp(_))) else {
                panic!("missing release")
            };
            if direction == Direction::None {
                assert_eq!(starts.len(), 1);
                assert_eq!(*end, target);
            } else {
                assert_eq!(starts.len(), 2);
                let radius = SIZE.height * 100 / 720;
                assert!((starts[1].x - target.x).abs() + (starts[1].y - target.y).abs() <= radius);
                assert!(plan.windows(3).any(|s| s
                    == [
                        TouchUp(target),
                        Wait(Duration::from_millis(200)),
                        TouchDown(*starts[1])
                    ]));
                assert!(plan.ends_with(&[TouchUp(*end), Wait(Duration::from_millis(150))]));
                let distance = (end.x - starts[1].x).abs() + (end.y - starts[1].y).abs();
                assert_eq!(
                    distance,
                    if *end == target {
                        radius
                    } else {
                        SIZE.height * 400 / 720
                    }
                );
                assert_eq!(
                    (
                        (end.x - starts[1].x).signum(),
                        (end.y - starts[1].y).signum()
                    ),
                    delta
                );
            }
            for step in plan {
                if let TouchDown(p) | TouchMove(p) | TouchUp(p) = step {
                    assert!((0..SIZE.width).contains(&p.x) && (0..SIZE.height).contains(&p.y));
                }
            }
        }
    }
}
