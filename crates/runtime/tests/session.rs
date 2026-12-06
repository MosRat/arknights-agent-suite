mod common;
use arknights_frame_ops::{Action, OperatorAction, Point};
use arknights_observe::{
    analysis::scanner::BattleState::*,
    projection::{Projection, ViewMode},
    vision::{FrameView, Patch, PortraitTemplate, slot_regions},
};
use arknights_plan::{Direction, TraceStatus, compile};
use arknights_runtime::*;
use common::*;

#[test]
fn stale_revision_blocks_writes_and_unchanged_samples_preserve_revision() {
    let m = Mock::new(paused(1, 1), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    m.publish(paused(2, 1));
    assert_eq!(s.observe_state().unwrap().state_rev, rev);
    m.publish(paused(3, 2));
    assert!(
        matches!(s.bind_slot(0,"A".into(),rev),Err(RuntimeError::StaleState{expected_rev,current_frame:2,..}) if expected_rev==rev)
    );
    assert!(matches!(
        s.skill(UnitTarget::Tile(TILE), rev, false),
        Err(RuntimeError::StaleState { .. })
    ));
    assert!(m.log().inputs.is_empty());
}
#[test]
fn preview_has_projected_steps_without_input_or_roster_mutation() {
    let m = Mock::new(paused(1, 3), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let r = s
        .deploy(DeployTarget::Slot(0), TILE, Direction::Right, rev, true)
        .unwrap();
    let pixel = Projection::new(
        &board(),
        SIZE.width as u32,
        SIZE.height as u32,
        ViewMode::DeploySide,
    )
    .unwrap()
    .tile_center(TILE)
    .unwrap();
    assert_eq!(
        r.target_pixel,
        Some((pixel.x.round() as i32, pixel.y.round() as i32))
    );
    assert!(r.dry_run && !r.planned_steps.unwrap().is_empty());
    assert_eq!((r.state_rev, r.confirmed_frame), (rev, 3));
    s.advance_delta(2, rev, true).unwrap();
    s.resume(rev, true).unwrap();
    s.toggle_speed(rev, true).unwrap();
    assert_eq!(m.log().size_queries, 0);
    assert!(
        s.trace().entries.is_empty()
            && s.roster().deployed().is_empty()
            && m.log().inputs.is_empty()
    );
    assert!(matches!(
        s.skill(UnitTarget::Tile([500, 500].into()), rev, true),
        Err(RuntimeError::ProjectionFailed(_))
    ));
}
#[test]
fn delayed_selection_repeats_only_the_operator_hotkey_at_the_same_frame() {
    let m = Mock::new(
        paused(1, 676),
        vec![obs(2, 676, PointTwoXPaused), paused(3, 676)],
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let receipt = s.skill(UnitTarget::Tile(TILE), rev, false).unwrap();
    assert_eq!(receipt.confirmed_frame, 676);
    let inputs = &m.log().inputs;
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[1], (2, Action::Selected(OperatorAction::Skill)));
}

#[test]
fn same_frame_transactions_update_roster_trace_and_use_independent_watermarks() {
    let m = Mock::new(
        paused(5, 20),
        vec![
            paused(6, 20),
            paused(6, 20),
            paused(7, 20),
            paused(8, 20),
            paused(9, 20),
        ],
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let rev = s.bind_slot(0, "A".into(), rev).unwrap().state_rev;
    let deploy = s
        .deploy(
            DeployTarget::Name("A".into()),
            TILE,
            Direction::Left,
            rev,
            false,
        )
        .unwrap();
    assert_eq!(s.roster().deployed()["A"], TILE);
    let skill = s
        .skill(UnitTarget::Name("A".into()), deploy.state_rev, false)
        .unwrap();
    let device = s
        .skill(UnitTarget::Tile(DEVICE), skill.state_rev, false)
        .unwrap();
    let retreat = s
        .retreat(UnitTarget::Name("A".into()), device.state_rev, false)
        .unwrap();
    assert_eq!(retreat.confirmed_frame, 20);
    assert!(s.roster().deployed().is_empty() && s.roster().occupant(TILE).is_none());
    assert!(
        s.trace()
            .entries
            .iter()
            .all(|e| e.status == TraceStatus::Confirmed && e.confirmed_frame == Some(20))
    );
    let exported = s.export_plan(Default::default());
    assert_eq!(exported.actions.len(), 4);
    assert!(compile(&exported, Some(&board().map)).plan.is_some());
    let inputs = &m.log().inputs;
    assert_eq!(
        inputs.iter().map(|(wm, _)| wm).copied().collect::<Vec<_>>(),
        [5, 6, 7, 8]
    );
    let point = Point {
        x: skill.target_pixel.unwrap().0,
        y: skill.target_pixel.unwrap().1,
    };
    assert_eq!(inputs[1].1, Action::Paused(point, OperatorAction::Skill));
    assert_ne!(skill.target_pixel, deploy.target_pixel);
    assert_ne!(device.target_pixel, skill.target_pixel);
}
#[test]
fn failed_or_cancelled_tactical_actions_do_not_commit() {
    let m = Mock::new(paused(1, 5), vec![obs(2, 6, OneXRunning)]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    assert!(matches!(
        s.deploy(DeployTarget::Slot(0), TILE, Direction::Right, rev, false),
        Err(RuntimeError::ConfirmationFailed { .. })
    ));
    assert_eq!(s.trace().entries[0].status, TraceStatus::Failed);
    s.abort_signal().abort();
    assert!(matches!(
        s.retreat(UnitTarget::Tile(TILE), rev, false),
        Err(RuntimeError::Aborted)
    ));
    assert_eq!(s.trace().entries[1].status, TraceStatus::Cancelled);
    assert!(
        s.roster().deployed().is_empty() && s.export_plan(Default::default()).actions.is_empty()
    );
}
#[test]
fn name_resolution_uses_ncc_refuses_ambiguity_and_prefers_explicit_binding() {
    let o = paused(1, 0);
    let patch = Patch::from_region(
        &FrameView::new(&o.frame).unwrap(),
        slot_regions(320, 180, 1., 2)[0],
    )
    .unwrap();
    let m = Mock::new(o, vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    assert!(matches!(
        s.deploy(
            DeployTarget::Name("A".into()),
            TILE,
            Direction::Right,
            rev,
            true
        ),
        Err(RuntimeError::UnresolvedTarget(_))
    ));
    let rev = s
        .register_template(
            PortraitTemplate {
                name: "A".into(),
                patch: patch.clone(),
            },
            rev,
        )
        .unwrap()
        .state_rev;
    s.deploy(
        DeployTarget::Name("A".into()),
        TILE,
        Direction::Up,
        rev,
        true,
    )
    .unwrap();
    let rev = s
        .register_template(
            PortraitTemplate {
                name: "B".into(),
                patch,
            },
            rev,
        )
        .unwrap()
        .state_rev;
    assert!(matches!(
        s.deploy(
            DeployTarget::Name("A".into()),
            TILE,
            Direction::Up,
            rev,
            true
        ),
        Err(RuntimeError::AmbiguousSlot(_))
    ));
    let rev = s.bind_slot(0, "A".into(), rev).unwrap().state_rev;
    s.deploy(
        DeployTarget::Name("A".into()),
        TILE,
        Direction::Up,
        rev,
        true,
    )
    .unwrap();
}
#[test]
fn screen_modes_share_snapshot_and_overlay_changes_png() {
    let m = Mock::new(paused(1, 0), vec![]);
    let mut s = m.session();
    let (snap, raw) = s.observe_screen(ViewMode::Normal, false, Some(80)).unwrap();
    let (same, grid) = s
        .observe_screen(ViewMode::DeploySide, true, Some(80))
        .unwrap();
    assert_eq!(snap.sample.frame_id, same.sample.frame_id);
    assert_eq!(&raw[16..20], &80u32.to_be_bytes());
    assert_ne!(raw, grid);
}

#[test]
fn input_failure_invalidates_receipt_revision_and_preserves_field() {
    let m = Mock::new(paused(1, 2), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    m.fail_input();
    assert!(matches!(
        s.deploy(DeployTarget::Slot(1), TILE, Direction::Up, rev, false),
        Err(RuntimeError::Input(_))
    ));
    assert!(matches!(
        s.deploy(DeployTarget::Slot(1), TILE, Direction::Up, rev, false),
        Err(RuntimeError::StaleState { .. })
    ));
    assert_eq!(m.log().inputs.len(), 1);
    assert!(s.roster().deployed().is_empty());
}

#[test]
fn change_to_deployment_bar_alone_invalidates_revision() {
    let m = Mock::new(paused(1, 2), vec![]);
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let mut changed = paused(2, 2);
    changed.frame.pixels = vec![0; changed.frame.pixels.len()].into();
    m.publish(changed);
    assert!(matches!(
        s.deploy(DeployTarget::Slot(1), TILE, Direction::Up, rev, false),
        Err(RuntimeError::StaleState { .. })
    ));
    assert!(m.log().inputs.is_empty());
}
#[test]
fn toggle_and_pause_wait_for_actual_state_changes() {
    let m = Mock::new(
        paused(1, 0),
        vec![
            paused(2, 0),
            obs(3, 0, TwoXPaused),
            paused(4, 0),
            obs(5, 1, OneXRunning),
            obs(6, 2, OneXRunning),
            paused(7, 3),
        ],
    );
    let mut s = m.session();
    let rev = s.observe_state().unwrap().state_rev;
    let rev = s.toggle_speed(rev, false).unwrap().state_rev;
    let rev = s.toggle_speed(rev, false).unwrap().state_rev;
    let rev = s.resume(rev, false).unwrap().state_rev;
    assert_eq!(s.pause(rev, false).unwrap().confirmed_frame, 3);
    assert_eq!(m.log().inputs.len(), 4);
}

#[test]
fn interactive_pause_and_resume_preserve_double_speed() {
    let m = Mock::new(
        obs(1, 0, TwoXRunning),
        vec![obs(2, 1, TwoXPaused), obs(3, 2, TwoXRunning)],
    );
    let mut session = m.session();
    let rev = session.observe_state().unwrap().state_rev;
    let rev = session.pause(rev, false).unwrap().state_rev;
    assert_eq!(
        session.observe_state().unwrap().sample.battle_state,
        TwoXPaused
    );
    session.resume(rev, false).unwrap();
    assert_eq!(
        session.observe_state().unwrap().sample.battle_state,
        TwoXRunning
    );
    assert_eq!(m.log().inputs.len(), 2);
}

#[test]
fn frame_step_rejects_double_speed_before_and_during_pulse() {
    let m = Mock::new(
        obs(1, 0, TwoXPaused),
        vec![obs(3, 1, TwoXRunning), paused(4, 1)],
    );
    let mut session = m.session();
    let rev = session.observe_state().unwrap().state_rev;
    assert!(matches!(
        session.advance_delta(1, rev, false),
        Err(RuntimeError::PreBarrierFailed { .. })
    ));
    assert!(m.log().inputs.is_empty());
    m.publish(paused(2, 0));
    let rev = session.observe_state().unwrap().state_rev;
    assert!(matches!(
        session.advance_delta(1, rev, false),
        Err(RuntimeError::ConfirmationFailed { .. })
    ));
}
#[test]
fn stage_selection_does_not_classify_menu_art_as_operator_cards() {
    let m = Mock::new(obs(1, 0, NotInBattle), vec![]);
    let mut session = m.session();
    assert!(session.observe_state().unwrap().slots.is_empty());
    m.publish(paused(2, 0));
    assert!(!session.observe_state().unwrap().slots.is_empty());
    m.publish(obs(3, 0, BeforeOrAfterBattle));
    assert!(session.observe_state().unwrap().slots.is_empty());
}
