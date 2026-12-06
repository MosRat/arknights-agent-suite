use arknights_frame_ops::*;
fn main() -> Result<(), PlanError> {
    let action = Action::Deploy(DeployParams {
        card: Point { x: 1000, y: 680 },
        target: Point { x: 560, y: 310 },
        direction: Direction::Right,
    });
    for step in action.plan(
        ClientSize {
            width: 1280,
            height: 720,
        },
        Timing::default(),
    )? {
        println!("{step:?}");
    }
    Ok(())
}
