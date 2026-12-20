# Installs the small, free sherpa-onnx speech models into the documented layout
# read by `phoenix_voice::sherpa_models::resolve_speech_models`:
#
#   <root>/stt/{encoder.onnx,decoder.onnx,joiner.onnx,tokens.txt}
#   <root>/tts/{model.onnx,tokens.txt,espeak-ng-data/}
#   <root>/vad/silero_vad.onnx
#
# The root is $env:PHOENIX_SPEECH_MODELS_DIR when set, otherwise
# %LOCALAPPDATA%\phoenix\models\speech. Nothing is written into the repository.
# Models are Apache-2.0/MIT from https://github.com/k2-fsa/sherpa-onnx.

$ErrorActionPreference = 'Stop'

$Root = if ($env:PHOENIX_SPEECH_MODELS_DIR) { $env:PHOENIX_SPEECH_MODELS_DIR } else { Join-Path $env:LOCALAPPDATA "phoenix\models\speech" }
$Asr = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models'
$Tts = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models'
$SttName = 'sherpa-onnx-streaming-zipformer-en-20M-2023-02-17'
# Kokoro int8 ships a lexicon, which English VITS/Piper models require in
# sherpa-onnx v2 (they have no espeak frontend and no phoneme-codepoint API).
$TtsName = 'kokoro-int8-en-v0_19'
$Work = Join-Path $Root '.downloads'

New-Item -ItemType Directory -Force -Path $Root, $Work | Out-Null

function Get-Asset([string]$url) {
    $file = Join-Path $Work (Split-Path $url -Leaf)
    if (-not (Test-Path $file)) {
        [Console]::Error.WriteLine("downloading $url")
        Invoke-WebRequest -Uri $url -OutFile $file -UseBasicParsing
    }
    $file
}

$sttArchive = Get-Asset "$Asr/$SttName.tar.bz2"
$ttsArchive = Get-Asset "$Tts/$TtsName.tar.bz2"
$sttSrc = Join-Path $Root $SttName
$ttsSrc = Join-Path $Root $TtsName
foreach ($pair in @(@($sttArchive, $sttSrc), @($ttsArchive, $ttsSrc))) {
    if (-not (Test-Path $pair[1])) {
        tar -xjf $pair[0] -C $Root
        if ($LASTEXITCODE -ne 0) { throw "tar failed to extract $($pair[0])" }
    }
}

function First-File([string]$dir, [string[]]$patterns) {
    foreach ($pattern in $patterns) {
        $match = Get-ChildItem -File $dir | Where-Object Name -like $pattern | Select-Object -First 1
        if ($match) { return $match.FullName }
    }
    throw "no file matching $($patterns -join ', ') in $dir"
}

$sttDst = Join-Path $Root 'stt'
New-Item -ItemType Directory -Force $sttDst | Out-Null
Copy-Item -Force (First-File $sttSrc @('encoder*.int8.onnx', 'encoder*.onnx')) (Join-Path $sttDst 'encoder.onnx')
Copy-Item -Force (First-File $sttSrc @('decoder*.onnx')) (Join-Path $sttDst 'decoder.onnx')
Copy-Item -Force (First-File $sttSrc @('joiner*.int8.onnx', 'joiner*.onnx')) (Join-Path $sttDst 'joiner.onnx')
Copy-Item -Force (Join-Path $sttSrc 'tokens.txt') (Join-Path $sttDst 'tokens.txt')

$ttsDst = Join-Path $Root 'tts'
# Replace any previous voice so a stale model cannot be paired with the wrong config.
if (Test-Path $ttsDst) { Remove-Item -Recurse -Force $ttsDst }
New-Item -ItemType Directory -Force $ttsDst | Out-Null
Copy-Item -Force (First-File $ttsSrc @('model.int8.onnx', '*.onnx')) (Join-Path $ttsDst 'model.onnx')
Copy-Item -Force (Join-Path $ttsSrc 'tokens.txt') (Join-Path $ttsDst 'tokens.txt')
foreach ($extra in @('voices.bin', 'lexicon-us-en.txt')) {
    if (Test-Path (Join-Path $ttsSrc $extra)) {
        Copy-Item -Force (Join-Path $ttsSrc $extra) (Join-Path $ttsDst $extra)
    }
}
if (Test-Path (Join-Path $ttsSrc 'espeak-ng-data')) {
    Copy-Item -Recurse -Force (Join-Path $ttsSrc 'espeak-ng-data') $ttsDst
}

$vadDst = Join-Path $Root 'vad'
New-Item -ItemType Directory -Force $vadDst | Out-Null
if (-not (Test-Path (Join-Path $vadDst 'silero_vad.onnx'))) {
    Invoke-WebRequest -Uri "$Asr/silero_vad.onnx" -OutFile (Join-Path $vadDst 'silero_vad.onnx') -UseBasicParsing
}

$Root
