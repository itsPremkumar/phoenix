# Emits the shared endpoint values as a shell/PowerShell-friendly env file.
# The output is gitignored; the tracked source is config/endpoints.json.
param([string]$Output = "")

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent
$source = Join-Path $root "config/endpoints.json"
if (-not (Test-Path $source)) { throw "Missing $source" }
$endpoints = Get-Content $source -Raw | ConvertFrom-Json

if ([string]::IsNullOrWhiteSpace($Output)) {
  $Output = Join-Path $root ".endpoints.env"
}
$lines = @(
  "PHOENIX_HOST=$($endpoints.host)",
  "PHOENIX_PORT=$($endpoints.phoenix)",
  "PHOENIX_DEV_UI_PORT=$($endpoints.dev_ui)",
  "SURREAL_PORT=$($endpoints.surreal)",
  "OLLAMA_PORT=$($endpoints.ollama)",
  "LM_STUDIO_PORT=$($endpoints.lm_studio)",
  "VLLM_PORT=$($endpoints.vllm)",
  "PEER_HINTS_PORT=$($endpoints.peer_hints)",
  "OTLP_PORT=$($endpoints.otlp)"
)
[System.IO.File]::WriteAllLines($Output, $lines, [System.Text.UTF8Encoding]::new($false))
Write-Output "Wrote $Output"
