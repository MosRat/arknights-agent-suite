//! 只读诊断。运行方式见根目录 README。
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use arknights_frame_ops::Timing;
    use arknights_frame_win32::{Region, detect_frame_rate};
    let mut args = std::env::args().skip(1);
    let pid = args
        .next()
        .ok_or("usage: frame_rate PID [cn|bili|tc|jp|kr|en]")?
        .parse()?;
    let region = match args.next().as_deref() {
        None | Some("cn" | "bili") => Region::China,
        Some("tc") => Region::Taiwan,
        Some("jp") => Region::Japan,
        Some("kr") => Region::Korea,
        Some("en") => Region::Global,
        _ => return Err("unknown region".into()),
    };
    let rate = detect_frame_rate(pid, region)?;
    let timing = Timing::default().with_detected_fps(rate.fps);
    println!(
        "source={:?} target_fps={} frame_ms={}",
        rate.source, rate.fps, timing.frame_ms
    );
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows is required to read game settings.");
    std::process::exit(1);
}
