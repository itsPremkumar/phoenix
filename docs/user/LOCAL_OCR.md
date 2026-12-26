# Local OCR (free, offline, CPU)

Phoenix can read text from images entirely on your machine with no API key and
no cloud cost, using [ocrs](https://github.com/robertknight/ocrs) 0.14.0 on the
pure-Rust [RTen](https://github.com/robertknight/rten) 0.28 runtime. Everything
is opt-in: with no models and no configuration, Phoenix reports local OCR as
not configured and keeps the existing tesseract/vision options untouched.

## 1. Install the models

From the repository root:

```powershell
$models = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\ocr\Install-OcrModels.ps1
```

This downloads the official ocrs ONNX models into
`%LOCALAPPDATA%\phoenix\models\ocr` (or `$env:PHOENIX_OCR_MODELS_DIR` when set)
in the layout the `phoenix-multimodal` plugin reads:

```
ocr/
  det.onnx    # text detection model
  rec.onnx    # text recognition model
  .downloads/ # verified source files, kept so a re-install needs no network
```

Every file is pinned by URL, size and SHA-256 inside the script and checked
before it is used. A re-run reuses the verified files and downloads nothing.
Models are never stored in the repository and are never downloaded at runtime.
Files from the retired RTen install (`det.rten`, `rec.rten`) and the retired
Paddle PP-OCR dictionary (`dict.txt`) are removed only after both new models
verify.

RTen 0.28 loads ONNX through its default `onnx_format` feature; the deprecated
`rten_format` feature is deliberately not enabled. A build without ONNX support
reports the local OCR engine as unavailable with an `EngineInit` detail naming
the model path.

## 2. Configure Phoenix

`phoenix.toml` is operator-owned, so apply this patch yourself (it is the only
place these fields live):

```toml
[tools]
ocr_local = true
ocr_models_dir = "C:/Users/<you>/AppData/Local/phoenix/models/ocr"
ocr_threads = 4
```

`ocr_threads` is the CPU thread budget used to key the shared engine cache; 4
is a reasonable default on a laptop and 2 is a conservative one. RTen itself
runs on its process-wide thread pool (`RTEN_NUM_THREADS`). Then restart the
server. The capability report (`GET /api/multimodal/capabilities`) shows the
local OCR engine (`ocrs`) as `available` only when both model files actually
load; a missing or corrupt file is named in the detail and the request is
refused with a typed error instead of falling back silently.

## 3. The models

| Installed file | Source asset | Size | SHA-256 |
|---|---|---:|---|
| `det.onnx` | [`text-detection.onnx`](https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx) | 2,499,479 bytes (2.38 MiB) | `a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe` |
| `rec.onnx` | [`text-recognition.onnx`](https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx) | 9,713,177 bytes (9.26 MiB) | `86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5` |

Total: 12,212,656 bytes (about 11.65 MiB). The assets come from
`https://ocrs-models.s3-accelerate.amazonaws.com/`, the bucket referenced by the
`download-models.sh` example shipped with `ocrs` and maintained by the
[ocrs-models](https://github.com/robertknight/ocrs-models) project. Upstream
withdrew the RTen-format variants in favour of ONNX
([ocrs#282](https://github.com/robertknight/ocrs/issues/282)); these are the
official ONNX exports. The sizes and SHA-256 values in the table were recorded
from the published objects on 2026-12-21 and are re-verified by the installer
after every download.

## 4. Licenses

- `ocrs` 0.14.0 and `rten` 0.28.0 crates: **MIT OR Apache-2.0** (the Phoenix
  crates stay MIT/Apache-2.0 too).
- The model weights: **CC-BY-SA-4.0**, as declared by the
  [ocrs-models license](https://github.com/robertknight/ocrs-models/blob/main/LICENSE.md)
  and the [model card](https://huggingface.co/robertknight/ocrs). They were
  trained on HierText (CC-BY-SA-4.0) and synthetic data by Robert Knight.
  Redistribution of the weights, or of derived output, carries the share-alike
  terms; the installer downloads them on the operator's machine.

## 5. Limits

- **Latin script only.** ocrs recognizes the Latin alphabet; other scripts need
  a different model.
- **Images only.** Phoenix does not rasterize PDFs for OCR; send an image.
- **CPU only.** No GPU is required or used.
- Handwriting, tables-to-markdown and full document parsing are out of scope.
- Input size is bounded by the OCR route limits; an oversize upload is rejected
  before inference.
- OCR output is untrusted reference data, like any other tool output.

## 6. Verify

Print the root and the hashes (the script itself already refuses a mismatch):

```powershell
$root = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\ocr\Install-OcrModels.ps1
Get-FileHash "$root\det.onnx", "$root\rec.onnx" -Algorithm SHA256
```

Expected SHA-256 values are the ones in the model table above.

With the server running, check the capability rows:

```powershell
# Default phoenix port from config/endpoints.json (8181):
Invoke-RestMethod http://127.0.0.1:8181/api/multimodal/capabilities
```

The real-model integration test reads a small valid PNG fixture and asserts a
known word. On Windows the native speech library must be on the link path, so
point `SHERPA_ONNX_LIB_DIR` at the pinned archive first:

```powershell
$env:SHERPA_ONNX_LIB_DIR = powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\speech\Get-SherpaNativeLib.ps1
$env:PHOENIX_OCR_MODELS_DIR = "$env:LOCALAPPDATA\phoenix\models\ocr"
$env:CARGO_TARGET_DIR = 'C:\phx-t'
cargo test -p phoenix-multimodal --test real_ocr --locked -j 1 -- --nocapture
```

Without `PHOENIX_OCR_MODELS_DIR` the gated test prints `UNRUN` and is never
counted as passed. A fixture-validity test runs unconditionally and decodes the
embedded PNG with the `image` crate.

## What runs where

- OCR inference: `phoenix-multimodal` plugin (`ocr` / `ocr_models` modules).
- Route: `/api/multimodal/ocr`; capability rows: `/api/multimodal/capabilities`.
- Engine and model names: `config/catalogs/`.
- Settings: `phoenix-config` (`tools.ocr_*`).
