# Shared console output helpers. Dot-source after Phoenix.Config.ps1.
# Moved verbatim from setup.ps1 (Write-Step/Ok/Info/Note/Fail) and
# dev-backend.ps1 (timestamped Write-DevStep) so every script prints alike.

function Write-Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }
function Write-Ok($msg) { Write-Host "    [ok] $msg" -ForegroundColor Green }
function Write-Info($msg) { Write-Host "    $msg" -ForegroundColor DarkGray }
function Write-Note($msg) { Write-Host "    $msg" -ForegroundColor Yellow }
function Write-Fail($msg) { Write-Host "    $msg" -ForegroundColor Red }

# dev-backend.ps1's timestamped variant, kept distinct so dev-loop output
# (and anyone grepping logs for it) is unchanged.
function Write-DevStep([string]$message) {
    $ts = (Get-Date).ToString("HH:mm:ss")
    Write-Host "[$ts] ==> $message" -ForegroundColor Cyan
}
