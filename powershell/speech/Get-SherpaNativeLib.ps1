# Fetches the pinned sherpa-onnx 2.0.4 static library for this platform,
# verifies its SHA-256 against the release checksum, extracts it into a local
# cache and prints the lib directory to point SHERPA_ONNX_LIB_DIR at.
# Nothing is extracted into the repository.
#
# The Windows archive must be the MD (dynamic CRT) build: Rust's MSVC target
# links /defaultlib:msvcrt, and the MT archive's static-CRT objects fail to
# link against it.
#
# Usage (the repository convention is an explicit bypass because the script is
# not signed):
#   $env:SHERPA_ONNX_LIB_DIR = powershell -NoProfile -ExecutionPolicy Bypass -File ./powershell/speech/Get-SherpaNativeLib.ps1

param(
    [switch]$Offline
)

$ErrorActionPreference = 'Stop'

$Version = 'v2.0.4'
$BaseUrl = "https://github.com/k2-fsa/sherpa-onnx/releases/download/$Version"

# Filename -> SHA-256, taken verbatim from the release's checksum.txt.
$Archives = @{
    'sherpa-onnx-v2.0.4-win-x64-static-MD-Release-lib.tar.bz2' = 'c9afb449c896c823fe29fb46d1a7e05fb064258547b3496ad227fad9f8ddaf07'
    'sherpa-onnx-v2.0.4-linux-x64-static-lib.tar.bz2'          = '26b2dcc7d07885bf3d0662c656bd6f8bdd24f83dad024fead68b1571aba052ed'
    'sherpa-onnx-v2.0.4-osx-arm64-static-lib.tar.bz2'          = '9ad41dac6b0dec78a6750a494eb596c9eadce91e0f232bfe1b361b1ced7cd25e'
    'sherpa-onnx-v2.0.4-osx-x64-static-lib.tar.bz2'            = '70a47de34c8a1708d80720940b3f197fefef690fd6837e1cbb1772527041a9a2'
}

if ($env:OS -eq 'Windows_NT') {
    if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { throw "unsupported Windows architecture: $env:PROCESSOR_ARCHITECTURE (only x64 is pinned)" }
    $Archive = 'sherpa-onnx-v2.0.4-win-x64-static-MD-Release-lib.tar.bz2'
} elseif ($IsLinux) {
    $Archive = 'sherpa-onnx-v2.0.4-linux-x64-static-lib.tar.bz2'
} elseif ($IsMacOS) {
    $Archive = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq 'Arm64') {
        'sherpa-onnx-v2.0.4-osx-arm64-static-lib.tar.bz2'
    } else {
        'sherpa-onnx-v2.0.4-osx-x64-static-lib.tar.bz2'
    }
} else {
    throw "unsupported platform for the pinned sherpa-onnx archive"
}

$Expected = $Archives[$Archive]
$CacheRoot = Join-Path $env:LOCALAPPDATA "phoenix\sherpa\$Version"
$Target = Join-Path $CacheRoot $Archive
$Extracted = Join-Path $CacheRoot ([IO.Path]::GetFileNameWithoutExtension([IO.Path]::GetFileNameWithoutExtension($Archive)))
$LibDir = Join-Path $Extracted 'lib'
New-Item -ItemType Directory -Force -Path $CacheRoot | Out-Null

if (-not (Test-Path $Target)) {
    if ($Offline) {
        throw "Offline build requires cached sherpa-onnx archive at '$Target' or explicit SHERPA_ONNX_LIB_DIR."
    }
    $Url = "$BaseUrl/$Archive"
    # Progress goes to stderr so the caller captures only the lib directory.
    [Console]::Error.WriteLine("downloading $Url")
    Invoke-WebRequest -Uri $Url -OutFile "$Target.part" -UseBasicParsing
    Move-Item -Force "$Target.part" $Target
}

$Actual = (Get-FileHash -Algorithm SHA256 -Path $Target).Hash.ToLowerInvariant()
if ($Actual -ne $Expected) {
    Remove-Item -Force $Target
    throw "checksum mismatch for $Archive`: expected $Expected, got $Actual (the download was removed; retry)"
}

if (-not (Test-Path $LibDir)) {
    tar -xjf $Target -C $CacheRoot
    if ($LASTEXITCODE -ne 0) { throw "tar failed to extract $Target (exit $LASTEXITCODE)" }
}

$LibDir
