//! Preserve the build target stamp after consolidating phoenix-build-info here.
//! Cargo's TARGET is public build metadata, not an operator credential or override.

fn main() -> Result<(), std::env::VarError> {
    let target = std::env::var("TARGET")?;
    println!("cargo:rustc-env=CODEX_BUILD_TARGET={target}");
    println!("cargo:rerun-if-changed=build.rs");
    Ok(())
}
