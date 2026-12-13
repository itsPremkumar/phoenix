# Emits the shared endpoint values as a shell/PowerShell-friendly env file.
# The output is gitignored; the tracked source is config/endpoints.json.
param([string]$Output = "")

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\shared\Phoenix.Config.ps1')
$root = Split-Path -Parent $MyInvocation.MyCommand.Path | Split-Path -Parent | Split-Path -Parent

if ([string]::IsNullOrWhiteSpace($Output)) {
  $Output = Join-Path $root ".endpoints.env"
}
# Use the resolved values (file + PHOENIX_* overrides applied by config.ps1),
# not the raw JSON: otherwise generated env files undo the operator's overrides.
$lines = @(
  "PHOENIX_HOST=$($script:PhoenixHost)",
  "PHOENIX_PORT=$($script:PhoenixPort)",
  "PHOENIX_DEV_UI_PORT=$($script:DevUiPort)",
  "SURREAL_PORT=$($script:SurrealPort)",
  "OLLAMA_PORT=$($script:OllamaPort)",
  "LM_STUDIO_PORT=$($script:LmStudioPort)",
  "VLLM_PORT=$($script:VllmPort)",
  "PEER_HINTS_PORT=$($script:PeerHintsPort)",
  "OTLP_PORT=$($script:OtlpPort)",
  "PHOENIX_TEST_SURREAL_PORT=$(if ($script:Endpoints.PSObject.Properties['test_surreal']) { [int]$script:Endpoints.test_surreal } else { 18000 })"
)
[System.IO.File]::WriteAllLines($Output, $lines, [System.Text.UTF8Encoding]::new($false))
Write-Output "Wrote $Output"
