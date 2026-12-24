param(
  [string]$Model = "LiquidAI/LFM3-Omni-2B-GGUF:Q4_K_M",
  [string]$Host = "127.0.0.1",
  [int]$Port = 9931,
  [switch]$RunOnly
)

$ErrorActionPreference = "Stop"

function Write-Step($msg) { Write-Host "[lfm3-omni] $msg" -ForegroundColor Cyan }

$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$runtimeDir = Join-Path $root ".runtime\llama-cpp"
New-Item -ItemType Directory -Force -Path $runtimeDir | Out-Null

$llamaServer = $null
try { $llamaServer = Get-Command llama-server -ErrorAction Stop } catch { $llamaServer = $null }
if (-not $llamaServer) {
  $local = Join-Path $runtimeDir "llama-server.exe"
  if (Test-Path $local) { $llamaServer = @{ Source = $local } }
}

if (-not $llamaServer -and -not $RunOnly) {
  Write-Step "llama-server not found. Install llama.cpp (v0.8.0 / b11960+)."
  Write-Step "Windows (WinGet): winget install llama.cpp"
  Write-Step "Or download release assets from https://github.com/ggml-org/llama.cpp/releases/tag/v0.8.0 and place llama-server.exe in $runtimeDir"
  throw "llama-server is required for full LFM3-Omni support."
}

$exe = if ($llamaServer.Source) { $llamaServer.Source } else { "llama-server" }
Write-Step "Using llama-server: $exe"
Write-Step "Model: $Model"
Write-Step "Starting OpenAI-compatible + realtime server on http://${Host}:$Port"
Write-Step "Requires ffmpeg in PATH for video input."

& $exe -hf $Model --reasoning off --host $Host --port $Port
