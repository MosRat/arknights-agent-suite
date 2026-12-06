#[cfg(windows)]
fn main() -> Result<std::process::ExitCode, Box<dyn std::error::Error>> {
    use arknights_frame_ops::Timing;
    use arknights_frame_win32::{
        Region, detect_frame_rate, detect_key_bindings, detect_ui_scaler, find_game_windows,
    };
    use arknights_observe::{
        analysis::roi::DEFAULT_UI_SCALER,
        capture::wgc::WgcController,
        clock::EmbeddedRulerClock,
        data::{ExternalMaaResourceProvider, ResourceProvider},
    };
    use arknights_plan::{Outcome, compile, parse_json};
    use arknights_runtime::{
        AgentSession, ReplayOptions, ReplayRunner, RuntimeError, SessionConfig, WindowsInput,
    };
    use std::{fs, path::PathBuf, process::ExitCode};

    const USAGE: &str = "replay_plan --plan FILE [--data-dir DIR] [--pid PID] [--region cn|tw|jp|kr|en] [--from-frame N] [--current-frame N] [--slots COUNT] [--bind-slot INDEX=NAME]... [--dry-run] [--report FILE] [--failure-dir DIR]\n--current-frame seeds a newly attached clock from a known paused frame (default 0). --from-frame skips the plan prefix only. Slot indices start at 0.";
    let mut args = std::env::args().skip(1);
    let (mut path, mut data, mut report_path) = (None, None, None);
    let mut pid: Option<u32> = None;
    let mut options = ReplayOptions::default();
    let mut region = Region::China;
    let mut bindings = Vec::new();
    let mut count = 12;
    let mut current_frame = 0;
    while let Some(key) = args.next() {
        let mut value = || args.next().ok_or(USAGE);
        match key.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--plan" => path = Some(value()?),
            "--data-dir" => data = Some(value()?),
            "--report" => report_path = Some(value()?),
            "--pid" => pid = Some(value()?.parse()?),
            "--from-frame" => options.start_from_frame = Some(value()?.parse()?),
            "--current-frame" => current_frame = value()?.parse()?,
            "--dry-run" => options.dry_run = true,
            "--failure-dir" => options.failure_screenshot_dir = Some(PathBuf::from(value()?)),
            "--slots" => count = value()?.parse()?,
            "--bind-slot" => {
                let arg = value()?;
                let (index, name) = arg.split_once('=').ok_or(USAGE)?;
                bindings.push((index.parse()?, name.to_owned()));
            }
            "--region" => {
                region = match value()?.as_str() {
                    "cn" => Region::China,
                    "tw" => Region::Taiwan,
                    "jp" => Region::Japan,
                    "kr" => Region::Korea,
                    "en" | "global" => Region::Global,
                    _ => return Err(USAGE.into()),
                }
            }
            _ => return Err(USAGE.into()),
        }
    }
    let document = parse_json(&fs::read_to_string(path.ok_or(USAGE)?)?)?;
    let mut provider = match data {
        Some(dir) => ExternalMaaResourceProvider::new(dir),
        None => ExternalMaaResourceProvider::from_env()?,
    };
    let stage_name = document
        .stage_name
        .as_deref()
        .ok_or("plan requires stage_name")?;
    let stage = provider.stage(stage_name)?.clone();
    let compiled = compile(&document, Some(&stage.map));
    let plan = compiled
        .plan
        .ok_or(RuntimeError::PlanInvalid(compiled.diagnostics))?;
    let windows = find_game_windows()?;
    let window = windows
        .iter()
        .filter(|w| pid.is_none_or(|p| p == w.pid))
        .max_by_key(|w| {
            (
                w.foreground,
                i64::from(w.size.width) * i64::from(w.size.height),
            )
        })
        .ok_or("no visible Arknights client matches PID")?;
    let scaler = detect_ui_scaler(region)?
        .or(document.plan.ui_scaler_hint)
        .unwrap_or(DEFAULT_UI_SCALER);
    let timing = match detect_frame_rate(window.pid, region) {
        Ok(rate) => Timing::default().with_detected_fps(rate.fps),
        Err(e) => {
            eprintln!("Frame rate unavailable ({e}), using 60 FPS timing");
            Timing::default()
        }
    };
    let input = WindowsInput {
        pid: window.pid,
        bindings: detect_key_bindings(region)?,
    };
    let clock = EmbeddedRulerClock::start_at(
        WgcController::new(Some(window.hwnd), None, None),
        document.plan.cost_recovery_required,
        scaler,
        current_frame,
    )?;
    let mut session = AgentSession::new(
        clock,
        input,
        stage_name,
        stage,
        SessionConfig {
            timing,
            ui_scaler: scaler,
            slot_count: count,
            ..Default::default()
        },
    );
    for (index, name) in bindings {
        let rev = session.observe_state()?.state_rev;
        session.bind_slot(index, name, rev)?;
    }
    let report = ReplayRunner::new(&mut session).run(&plan, options)?;
    let json = serde_json::to_string_pretty(&report)?;
    if let Some(path) = report_path {
        fs::write(path, &json)?;
    }
    println!("{json}");
    Ok(
        if matches!(
            report.outcome,
            Outcome::Completed | Outcome::CompletedWithDrift
        ) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        },
    )
}
#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("replay_plan requires a Windows game client");
    std::process::ExitCode::FAILURE
}
