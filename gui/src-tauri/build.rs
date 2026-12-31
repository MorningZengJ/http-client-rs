fn main() {
    // Trash restore (`trash::os_limited`) only exists on Windows and
    // Freedesktop Unix. Expose that as one cfg so the undo/redo stack and
    // the commands that use it stay gated together instead of repeating the
    // target predicate at every item.
    println!("cargo::rustc-check-cfg=cfg(httpc_trash_restore)");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let families = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
    let unix = families.split(',').any(|family| family == "unix");
    let restore_supported = target_os == "windows"
        || (unix && !matches!(target_os.as_str(), "macos" | "ios" | "android"));
    if restore_supported {
        println!("cargo::rustc-cfg=httpc_trash_restore");
    }

    tauri_build::build()
}
