/// Starts the OS dictation (Windows: Win+H, macOS: `startDictation:` action).
#[cfg(windows)]
#[tauri::command]
pub fn start_dictation() -> Result<(), String> {
    use enigo::{Direction, Enigo, Key, Keyboard, Settings};
    let mut enigo = Enigo::new(&Settings::default()).map_err(|_| "keyboard init failed".to_string())?;
    enigo
        .key(Key::Meta, Direction::Press)
        .map_err(|_| "key press failed".to_string())?;
    // virtual key VK_H (0x48) via Key::Other; raw() takes a scan code.
    let click = enigo.key(Key::Other(0x48), Direction::Click);
    let release = enigo.key(Key::Meta, Direction::Release);
    click.map_err(|_| "key click failed".to_string())?;
    release.map_err(|_| "key release failed".to_string())?;
    Ok(())
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub fn start_dictation(app: tauri::AppHandle) -> Result<(), String> {
    app.run_on_main_thread(|| {
        use objc2::{sel, MainThreadMarker};
        use objc2_app_kit::NSApplication;
        if let Some(mtm) = MainThreadMarker::new() {
            let nsapp = NSApplication::sharedApplication(mtm);
            unsafe {
                let _ = nsapp.sendAction_to_from(sel!(startDictation:), None, None);
            }
        }
    })
    .map_err(|_| "main thread dispatch failed".to_string())
}

#[cfg(not(any(windows, target_os = "macos")))]
#[tauri::command]
pub fn start_dictation() -> Result<(), String> {
    Err("unsupported".to_string())
}
