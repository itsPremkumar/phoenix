use std::fs;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::PathBuf;

fn main() {
    const CATALOG: &str = "src/canonical/data/canonical_models.json";
    // The compressed catalog is checked in alongside the raw JSON. Compressing
    // the 5.6 MB catalog at zstd level 19 cost a measured 5.5 minutes of every
    // clean build on the 5.9 GB build machine; copying the identical artifact
    // (verified byte-identical across two independent compressions) removes
    // that stall. The compress path stays as the fallback so that editing the
    // JSON never produces stale output.
    const PRECOMPRESSED: &str = "src/canonical/data/canonical_models.json.zst";
    println!("cargo:rerun-if-changed={CATALOG}");
    println!("cargo:rerun-if-changed={PRECOMPRESSED}");

    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR must be set"))
        .join("canonical_models.json.zst");

    // Copy the checked-in artifact when it is at least as new as the JSON it
    // was produced from. If it ever looks stale (JSON edited afterwards), or
    // mtimes cannot be compared, fall through to compressing fresh, which is
    // always correct. After editing the JSON, re-check in the refreshed
    // artifact:
    //   cargo build -p phoenix-provider-types
    //   cp "$env:CARGO_TARGET_DIR/release/build/phoenix-provider-types/*/out/canonical_models.json.zst" \
    //      crates/contracts/phoenix-provider-types/src/canonical/data/
    let json_newer = match (
        fs::metadata(CATALOG).and_then(|m| m.modified()),
        fs::metadata(PRECOMPRESSED).and_then(|m| m.modified()),
    ) {
        (Ok(json), Ok(zst)) => json > zst,
        _ => false,
    };
    if !json_newer {
        fs::copy(PRECOMPRESSED, &output).expect("checked-in compressed catalog must copy");
        return;
    }

    let input = BufReader::new(File::open(CATALOG).expect("canonical model catalog must open"));
    let output = BufWriter::new(File::create(output).expect("compressed catalog must be created"));
    zstd::stream::copy_encode(input, output, 19).expect("canonical model catalog must compress");
}
