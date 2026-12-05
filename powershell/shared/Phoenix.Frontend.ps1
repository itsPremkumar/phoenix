# Shared frontend build. Dot-source only; defining the function has no side
# effects. Merged from the identical blocks in setup.ps1 and
# package-windows.ps1: Push-Location into the frontend directory,
# `bun install --frozen-lockfile`, throw on a nonzero exit, then
# `bun run build`, throw on a nonzero exit, Pop-Location in finally.
# The two callers threw different messages, so both are parameterized here
# to preserve each caller's text exactly: setup.ps1 uses the defaults
# (lockfile mismatch and "bun build failed with exit code <n>"), while
# package-windows.ps1 passes its own "bun install failed" / "bun build failed".

function Invoke-PhoenixFrontendBuild {
    param(
        [string]$FrontendPath = 'frontend',
        [string]$LockfileMismatchMessage = 'Bun lockfile did not match; run bun install and review the bun.lock change.',
        [string]$BuildFailedMessage = ''
    )
    Push-Location $FrontendPath
    try {
        bun install --frozen-lockfile
        if ($LASTEXITCODE -ne 0) {
            throw $LockfileMismatchMessage
        }
        bun run build
        if ($LASTEXITCODE -ne 0) {
            if ($BuildFailedMessage) {
                throw $BuildFailedMessage
            }
            throw "bun build failed with exit code $LASTEXITCODE"
        }
    }
    finally {
        Pop-Location
    }
}
