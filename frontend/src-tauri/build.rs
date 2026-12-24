fn main() -> Result<(), Box<dyn std::error::Error>> {
    let target = std::env::var("TARGET")?;
    // Tauri externalBin sidecars include the exact build target in their filename.
    println!("cargo:rustc-env=PHOENIX_TAURI_TARGET={target}");
    tauri_build::build();
    Ok(())
}
