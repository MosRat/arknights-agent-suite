#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use arknights_frame_win32::{Region, detect_ui_scaler, find_game_windows};
    use arknights_observe::{
        analysis::roi::DEFAULT_UI_SCALER,
        capture::wgc::WgcController,
        clock::{EmbeddedRulerClock, FrameClock},
        data::{ExternalMaaResourceProvider, ResourceProvider},
        overlay::annotated_png,
        projection::ViewMode,
        vision::deployment_slots,
    };
    let mut args = std::env::args().skip(1);
    let usage = "observe_probe PID [--png FILE] [--stage ID] [--data-dir DIR] [--deploy-side] [--slots COUNT] [--max-width PX]";
    let pid: u32 = args.next().ok_or(usage)?.parse()?;
    let (mut png, mut stage_id, mut data_dir, mut max_width) = (None, None, None, None);
    let mut mode = ViewMode::Normal;
    let mut count = 12;
    while let Some(option) = args.next() {
        match option.as_str() {
            "--png" => png = Some(args.next().ok_or(usage)?),
            "--stage" => stage_id = Some(args.next().ok_or(usage)?),
            "--data-dir" => data_dir = Some(args.next().ok_or(usage)?),
            "--slots" => count = args.next().ok_or(usage)?.parse()?,
            "--max-width" => max_width = Some(args.next().ok_or(usage)?.parse()?),
            "--deploy-side" => mode = ViewMode::DeploySide,
            _ => return Err(usage.into()),
        }
    }
    let mut provider;
    let stage = if let Some(id) = stage_id {
        provider = match data_dir {
            Some(path) => ExternalMaaResourceProvider::new(path),
            None => ExternalMaaResourceProvider::from_env()?,
        };
        Some(provider.stage(&id)?)
    } else {
        None
    };
    let window = find_game_windows()?
        .into_iter()
        .filter(|w| w.pid == pid)
        .max_by_key(|w| i64::from(w.size.width) * i64::from(w.size.height))
        .ok_or("no visible game window for PID")?;
    let scaler = detect_ui_scaler(Region::China)?.unwrap_or(DEFAULT_UI_SCALER);
    let clock = EmbeddedRulerClock::start(
        WgcController::new(Some(window.hwnd), None, None),
        1.0,
        scaler,
    )?;
    let mut watermark = 0;
    for _ in 0..120 {
        let o = clock.wait_sample_after(watermark, std::time::Duration::from_secs(3))?;
        watermark = o.sample.frame_id;
        println!(
            "{} {} {}",
            watermark,
            o.sample.elapsed_frames,
            o.sample.battle_state.as_str()
        );
        if let Some(path) = png.take() {
            let slots = deployment_slots(&o.frame, scaler, o.visible_slot_count(count), &[])?;
            std::fs::write(&path, annotated_png(&o, stage, mode, &slots, max_width)?)?;
            eprintln!("saved observation {watermark} to {path}");
        }
    }
    Ok(())
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Windows required");
}
