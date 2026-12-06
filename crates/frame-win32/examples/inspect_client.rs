#[cfg(windows)]
fn main() -> std::io::Result<()> {
    use arknights_frame_win32::*;
    let region = Region::China;
    println!(
        "CN keys={:?} ui_scaler={:?}",
        detect_key_bindings_with_source(region)?,
        detect_ui_scaler(region)?
    );
    println!(
        "caller_integrity={:?}",
        process_integrity(std::process::id())
    );
    let windows = find_game_windows()?;
    println!("{} visible game window(s)", windows.len());
    for w in windows {
        println!(
            "{w:?} frame_rate={:?} target_integrity={:?}",
            detect_frame_rate(w.pid, region)?,
            process_integrity(w.pid)
        );
    }
    Ok(())
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Windows required");
}
