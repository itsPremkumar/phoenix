# Installs the official ocrs OCR models into the layout read by
# `phoenix_multimodal::ocr_models::resolve_ocr_models`:
#
#   <root>/det.onnx   text detection model
#   <root>/rec.onnx   text recognition model
#
# Source: https://ocrs-models.s3-accelerate.amazonaws.com/, the bucket the ocrs
# project publishes its ONNX models to (see examples/download-models.sh in the
# ocrs crate). These are the official ONNX exports consumed by RTen's default
# `onnx_format` support; the withdrawn `.rten` variants are not used. The
# sizes and SHA-256 values below were recorded from the published objects, and
# the script re-verifies both after every download and refuses a mismatch.
#
# The root is $env:PHOENIX_OCR_MODELS_DIR when set, otherwise
# %LOCALAPPDATA%\phoenix\models\ocr. Nothing is written into the repository.
#
# An existing verified file is reused, so a re-run downloads nothing. Verified
# downloads are kept in <root>\.downloads so even a deleted target can be
# restored without network access.
#
# Files from the retired RTen install (det.rten, rec.rten and their staged
# downloads) and from the retired Paddle PP-OCR install (dict.txt and its
# staged downloads) are removed only after both new models verify.
#
# The script prints only the root path on stdout; progress goes to stderr.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$osPlatform = [System.Runtime.InteropServices.OSPlatform]
$isWindowsOs = [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform($osPlatform::Windows)
$isLinuxOs = [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform($osPlatform::Linux)
$isMacOs = [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform($osPlatform::OSX)
if (-not ($isWindowsOs -or $isLinuxOs -or $isMacOs)) {
    throw "local OCR is not supported on this platform: $([System.Runtime.InteropServices.RuntimeInformation]::OSDescription)"
}

$envRoot = [Environment]::GetEnvironmentVariable('PHOENIX_OCR_MODELS_DIR')
$localAppData = [Environment]::GetEnvironmentVariable('LOCALAPPDATA')
if ($envRoot) {
    $Root = $envRoot
}
elseif ($isWindowsOs -and $localAppData) {
    $Root = Join-Path (Join-Path (Join-Path $localAppData 'phoenix') 'models') 'ocr'
}
else {
    throw 'set PHOENIX_OCR_MODELS_DIR to choose the model root; LOCALAPPDATA is only available on Windows.'
}
$Downloads = Join-Path $Root '.downloads'

# Target is the name the ocrs resolver expects. Size is the recorded byte size,
# checked after the hash so a mismatch is diagnosable.
$Assets = @(
    @{
        Name   = 'text-detection.onnx'
        Sha256 = 'a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe'
        Size   = 2499479
        Url    = 'https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx'
        Target = 'det.onnx'
    },
    @{
        Name   = 'text-recognition.onnx'
        Sha256 = '86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5'
        Size   = 9713177
        Url    = 'https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx'
        Target = 'rec.onnx'
    }
)

# Files written by the retired RTen and Paddle PP-OCR installers; removed after
# the new models verify so a failed upgrade never leaves the directory without
# models. The Paddle detector/recognizer reused the det.onnx/rec.onnx names, so
# a stale copy is replaced through the checksum check above, not this list.
$LegacyTargets = @('det.rten', 'rec.rten', 'dict.txt')
$LegacyDownloads = @(
    'text-detection-ssfbcj81.rten',
    'text-rec-checkpoint-s52qdbqt.rten',
    'pp-ocrv6_tiny_det.onnx',
    'en_pp-ocrv5_mobile_rec.onnx',
    'ppocrv5_en_dict.txt'
)

function Get-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Assert-Asset([string]$Path, [hashtable]$Asset) {
    $actual = Get-Sha256 $Path
    if ($actual -ne $Asset.Sha256) {
        throw "SHA-256 mismatch for $($Asset.Name): expected $($Asset.Sha256), got $actual ($Path)"
    }
    $size = (Get-Item -LiteralPath $Path).Length
    if ($size -ne $Asset.Size) {
        throw "Size mismatch for $($Asset.Name): expected $($Asset.Size) bytes, got $size ($Path)"
    }
}

$null = New-Item -ItemType Directory -Force -Path $Root, $Downloads

foreach ($asset in $Assets) {
    $final = Join-Path $Root $asset.Target
    if (Test-Path -LiteralPath $final) {
        if ((Get-Sha256 $final) -eq $asset.Sha256) {
            [Console]::Error.WriteLine("cached $($asset.Target)")
            continue
        }
        [Console]::Error.WriteLine("replacing $($asset.Target): checksum mismatch")
    }

    $staged = Join-Path $Downloads $asset.Name
    if ((Test-Path -LiteralPath $staged) -and ((Get-Sha256 $staged) -eq $asset.Sha256)) {
        [Console]::Error.WriteLine("reusing verified download $($asset.Name)")
    }
    else {
        if (Test-Path -LiteralPath $staged) { Remove-Item -LiteralPath $staged -Force }
        [Console]::Error.WriteLine("downloading $($asset.Url)")
        Invoke-WebRequest -Uri $asset.Url -OutFile $staged -UseBasicParsing
        Assert-Asset $staged $asset
    }

    Copy-Item -LiteralPath $staged -Destination $final -Force
    Assert-Asset $final $asset
    [Console]::Error.WriteLine("installed $($asset.Target)")
}

foreach ($legacy in $LegacyTargets) {
    $path = Join-Path $Root $legacy
    if (Test-Path -LiteralPath $path) {
        Remove-Item -LiteralPath $path -Force
        [Console]::Error.WriteLine("removed stale model file $legacy")
    }
}
foreach ($legacy in $LegacyDownloads) {
    $path = Join-Path $Downloads $legacy
    if (Test-Path -LiteralPath $path) {
        Remove-Item -LiteralPath $path -Force
        [Console]::Error.WriteLine("removed stale staged download $legacy")
    }
}

$Root
