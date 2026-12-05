<#
.SYNOPSIS
    Seed the Phoenix completion ledger with realistic demonstration scopes.

.DESCRIPTION
    Creates three scopes through the completion HTTP API so the operator UI has
    real data to render:

      scope-demo-release  an active scope with tasks in several states, a
                          dispatch that started and returned, passing file
                          gates, a failed gate and a blocked shell gate.
      scope-demo-parity   a scope taken all the way to finalization.
      scope-demo-refused  a plan the contract validator refuses; it is persisted
                          with its findings so the UI can show the refusal.

    The script is safe to re-run: an existing scope is reported and left alone.

.EXAMPLE
    ./scripts/seed-completion-demo.ps1
#>
[CmdletBinding()]
param(
    [string]$PhoenixUrl = ""
)

$ErrorActionPreference = "Stop"
. (Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'powershell/shared/Phoenix.Config.ps1')
if ([string]::IsNullOrWhiteSpace($PhoenixUrl)) { $PhoenixUrl = Get-PhoenixUrl }
$script:headers = @{ "Content-Type" = "application/json" }

function Invoke-Api {
    param(
        [string]$Method,
        [string]$Path,
        $Body = @{}
    )
    $uri = "$PhoenixUrl$Path"
    $payload = if ($null -eq $Body) { "{}" } else { $Body | ConvertTo-Json -Depth 30 -Compress }
    try {
        if ($Method -eq "GET") {
            return Invoke-RestMethod -Method GET -Uri $uri -Headers $script:headers -TimeoutSec 60
        }
        return Invoke-RestMethod -Method $Method -Uri $uri -Headers $script:headers -Body $payload -TimeoutSec 60
    } catch {
        $detail = $_.ErrorDetails.Message
        if (-not $detail) { $detail = $_.Exception.Message }
        throw "$Method $Path failed: $detail"
    }
}

function Get-ScopeOrNull {
    param([string]$ScopeId)
    try {
        return Invoke-Api -Method GET -Path "/api/completion/scopes/$ScopeId"
    } catch {
        return $null
    }
}

function New-DemoScope {
    param(
        [string]$ScopeId,
        [hashtable]$Body
    )
    if (Get-ScopeOrNull -ScopeId $ScopeId) {
        Write-Host "  $ScopeId already exists - leaving it alone" -ForegroundColor DarkGray
        return $false
    }
    Invoke-Api -Method POST -Path "/api/completion/scopes" -Body $Body | Out-Null
    Write-Host "  created $ScopeId" -ForegroundColor Green
    return $true
}

Write-Host "Seeding completion demo data at $PhoenixUrl" -ForegroundColor Cyan

$health = Invoke-Api -Method GET -Path "/api/completion/health"
Write-Host "  engine health: $($health.status) checks=$($health.checks -join ', ')" -ForegroundColor DarkGray

# ---------------------------------------------------------------------------
# 1. An active release scope with real task and gate state.
# ---------------------------------------------------------------------------
$release = @{
    scope_id = "scope-demo-release"
    title = "Ship the completion engine"
    request = "Finish the Alpha/Phoenix completion contract, prove it with gates, and hand the operator a live ledger."
    mode = "normal"
    thread_id = $null
    requirements = @(
        @{
            requirement_id = "req-manifest"
            intent = "The workspace builds from a parsed manifest"
            observable = "Cargo.toml contains a [workspace] table"
            mandatory = $true
            task_id = "task-api"
            gate_ids = @("gate-manifest")
        },
        @{
            requirement_id = "req-readme"
            intent = "The repository explains itself"
            observable = "README.md exists and is non-trivial"
            mandatory = $true
            task_id = "task-api"
            gate_ids = @("gate-readme")
        },
        @{
            requirement_id = "req-ui"
            intent = "The operator UI renders the ledger"
            observable = "the frontend ignores build output and an operator signs off"
            mandatory = $true
            task_id = "task-ui"
            gate_ids = @("gate-ignore", "gate-manual")
        },
        @{
            requirement_id = "req-shell"
            intent = "A smoke command runs in this workspace"
            observable = "cargo --version exits zero"
            mandatory = $true
            task_id = "task-docs"
            gate_ids = @("gate-smoke")
        }
    )
    tasks = @(
        @{
            task_id = "task-api"
            title = "Persist the completion API"
            objective = "Store scopes, contracts, tasks, gates, dispatches and evidence in SurrealDB."
            state = "waiting"
            expected_outputs = @("crates/hosts/phoenix-api/src/routes/parity/completion.rs")
        },
        @{
            task_id = "task-ui"
            title = "Wire the operator UI"
            objective = "Render every completion surface from the ledger instead of inventing state."
            state = "waiting"
            depends_on = @("task-api")
            expected_outputs = @("frontend/src/components/sections/CompletionSection.tsx")
        },
        @{
            task_id = "task-docs"
            title = "Publish the runbook"
            objective = "Document how the engine decides a scope is complete."
            state = "waiting"
            depends_on = @("task-api")
        },
        @{
            task_id = "task-review"
            title = "Operator acceptance review"
            objective = "A named operator reviews the finished scope."
            state = "waiting"
            depends_on = @("task-docs")
        }
    )
    gates = @(
        @{
            gate_id = "gate-manifest"
            title = "Workspace manifest parses"
            task_id = "task-api"
            check_ref = "file.exists"
            parameters = @{ path = "Cargo.toml" }
            expectation = @{ required_markers = @("[workspace]") }
            required = $true
        },
        @{
            gate_id = "gate-readme"
            title = "README is present"
            task_id = "task-api"
            check_ref = "file.exists"
            parameters = @{ path = "README.md" }
            expectation = @{ min_bytes = 10 }
            required = $true
        },
        @{
            gate_id = "gate-ignore"
            title = "Build output is ignored"
            task_id = "task-ui"
            check_ref = "file.exists"
            parameters = @{ path = ".gitignore" }
            expectation = @{ min_bytes = 1 }
            required = $true
        },
        @{
            gate_id = "gate-manual"
            title = "Operator signs off the UI"
            task_id = "task-ui"
            check_ref = "manual.review"
            expectation = @{}
            required = $true
            approval_policy = "manual"
        },
        @{
            gate_id = "gate-smoke"
            title = "cargo --version exits zero"
            task_id = "task-docs"
            check_ref = "command.run"
            parameters = @{ argv = @("cargo", "--version") }
            expectation = @{ exit_code = 0 }
            required = $true
        },
        @{
            gateway_note = "a second manual gate keeps the review surface populated"
            gate_id = "gate-final-review"
            title = "Final acceptance review"
            task_id = "task-review"
            check_ref = "manual.review"
            expectation = @{}
            required = $true
            approval_policy = "manual"
        }
    )
}

New-DemoScope -ScopeId "scope-demo-release" -Body $release | Out-Null

$releaseScope = Get-ScopeOrNull -ScopeId "scope-demo-release"
if ($releaseScope -and $releaseScope.scope.status -in @("planning", "draft")) {
    try {
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/start" -Body @{} | Out-Null
        Write-Host "  started scope-demo-release" -ForegroundColor DarkGray
    } catch {
        Write-Host "  start: $($_.Exception.Message)" -ForegroundColor Yellow
    }

    # One dispatch that is requested, started, and returned with an artifact.
    try {
        $dispatch = Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/dispatch" -Body @{
            task_id = "task-api"
            agent = "phoenix-relay"
            detail = "Run the persistence layer through its gates"
        }
        $dispatchId = $dispatch.dispatch_id
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/dispatches/$dispatchId/confirm" -Body @{ handle = "relay-run-42" } | Out-Null
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/dispatches/$dispatchId/return" -Body @{
            reason = "Committed the ledger handlers"
            artifacts = @(@{ path = "crates/hosts/phoenix-api/src/routes/parity/completion.rs"; note = "handler module" })
        } | Out-Null
        Write-Host "  recorded dispatch $dispatchId" -ForegroundColor DarkGray
    } catch {
        Write-Host "  dispatch: $($_.Exception.Message)" -ForegroundColor Yellow
    }

    # task-api passes both of its file gates.
    try {
        $verify = Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/tasks/task-api/verify" -Body @{ mode = "verify"; worker = "phoenix-relay" }
        Write-Host "  task-api outcomes: $($verify.outcomes | ConvertTo-Json -Compress)" -ForegroundColor DarkGray
    } catch {
        Write-Host "  verify task-api: $($_.Exception.Message)" -ForegroundColor Yellow
    }

    # task-ui: its file gate passes, its manual gate stays not_run until review.
    try {
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/tasks/task-ui/verify" -Body @{ mode = "verify"; worker = "ui-bot" } | Out-Null
    } catch {
        Write-Host "  verify task-ui (first): $($_.Exception.Message)" -ForegroundColor Yellow
    }
    try {
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/gates/gate-manual/review" -Body @{
            reviewer = "reviewer"
            verdict = "pass"
            notes = "The completion views render measured state, including unavailable reads."
        } | Out-Null
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/tasks/task-ui/verify" -Body @{ mode = "verify"; worker = "ui-bot" } | Out-Null
        Write-Host "  task-ui reviewed and verified" -ForegroundColor DarkGray
    } catch {
        Write-Host "  review task-ui: $($_.Exception.Message)" -ForegroundColor Yellow
    }

    # task-docs hits the shell gate; shell is disabled, so the gate is blocked.
    try {
        $blocked = Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-release/tasks/task-docs/verify" -Body @{ mode = "verify"; worker = "docs-bot" }
        Write-Host "  task-docs blocked: $($blocked.blocked | ConvertTo-Json -Compress)" -ForegroundColor DarkGray
    } catch {
        Write-Host "  verify task-docs: $($_.Exception.Message)" -ForegroundColor Yellow
    }
}

# ---------------------------------------------------------------------------
# 2. A scope taken all the way through finalization.
# ---------------------------------------------------------------------------
$parity = @{
    scope_id = "scope-demo-parity"
    title = "Prove Alpha parity on the ledger"
    request = "Close the completion gap and record evidence that every requirement is observable."
    mode = "normal"
    requirements = @(
        @{
            requirement_id = "req-doc"
            intent = "The project documents its own contract"
            observable = "README.md exists"
            mandatory = $true
            task_id = "task-doc"
            gate_ids = @("gate-doc")
        },
        @{
            requirement_id = "req-workspace"
            intent = "The manifest is a workspace manifest"
            observable = "Cargo.toml contains [workspace]"
            mandatory = $true
            task_id = "task-manifest"
            gate_ids = @("gate-workspace")
        }
    )
    tasks = @(
        @{ task_id = "task-doc"; title = "Verify documentation"; objective = "Prove the README exists."; state = "waiting" },
        @{ task_id = "task-manifest"; title = "Verify the manifest"; objective = "Prove the workspace manifest is intact."; state = "waiting" }
    )
    gates = @(
        @{
            gate_id = "gate-doc"
            title = "README exists"
            task_id = "task-doc"
            check_ref = "file.exists"
            parameters = @{ path = "README.md" }
            expectation = @{ min_bytes = 10 }
            required = $true
        },
        @{
            gate_id = "gate-workspace"
            title = "Workspace table present"
            task_id = "task-manifest"
            check_ref = "file.exists"
            parameters = @{ path = "Cargo.toml" }
            expectation = @{ required_markers = @("[workspace]") }
            required = $true
        }
    )
}

New-DemoScope -ScopeId "scope-demo-parity" -Body $parity | Out-Null
$parityScope = Get-ScopeOrNull -ScopeId "scope-demo-parity"
if ($parityScope -and $parityScope.scope.status -notin @("complete", "partial", "failed", "cancelled", "handoff_required")) {
    try {
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-parity/start" -Body @{} | Out-Null
        foreach ($taskId in @("task-doc", "task-manifest")) {
            Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-parity/tasks/$taskId/verify" -Body @{ mode = "verify"; worker = "parity-bot" } | Out-Null
        }
        $final = Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-parity/finalize" -Body @{ worker = "parity-bot"; rerun_required = $false }
        Write-Host "  finalized scope-demo-parity: $($final.status)" -ForegroundColor DarkGray
    } catch {
        Write-Host "  finalize scope-demo-parity: $($_.Exception.Message)" -ForegroundColor Yellow
    }
}

# ---------------------------------------------------------------------------
# 3. A scope that reaches a complete final report.
# ---------------------------------------------------------------------------
$complete = @{
    scope_id = "scope-demo-green"
    title = "A scope that closes cleanly"
    request = "The project documents its own contract; The manifest is a workspace manifest"
    mode = "normal"
    requirements = @(
        @{
            requirement_id = "req-doc"
            intent = "The project documents its own contract"
            observable = "README.md exists with content"
            mandatory = $true
            task_id = "task-doc"
            gate_ids = @("gate-doc")
        },
        @{
            requirement_id = "req-manifest"
            intent = "The manifest is a workspace manifest"
            observable = "Cargo.toml contains [workspace]"
            mandatory = $true
            task_id = "task-manifest"
            gate_ids = @("gate-manifest")
        }
    )
    tasks = @(
        @{ task_id = "task-doc"; title = "Verify documentation"; objective = "Prove the README exists."; state = "waiting" },
        @{ task_id = "task-manifest"; title = "Verify the manifest"; objective = "Prove the workspace manifest is intact."; state = "waiting" }
    )
    gates = @(
        @{
            gate_id = "gate-doc"
            title = "README exists"
            task_id = "task-doc"
            check_ref = "file.exists"
            parameters = @{ path = "README.md" }
            expectation = @{ min_bytes = 10 }
            required = $true
        },
        @{
            gate_id = "gate-manifest"
            title = "Workspace table present"
            task_id = "task-manifest"
            check_ref = "file.exists"
            parameters = @{ path = "Cargo.toml" }
            expectation = @{ required_markers = @("[workspace]") }
            required = $true
        }
    )
}

New-DemoScope -ScopeId "scope-demo-green" -Body $complete | Out-Null
$completeScope = Get-ScopeOrNull -ScopeId "scope-demo-green"
if ($completeScope -and $completeScope.scope.status -in @("planning", "draft")) {
    try {
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-green/start" -Body @{} | Out-Null
        foreach ($taskId in @("task-doc", "task-manifest")) {
            Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-green/tasks/$taskId/verify" -Body @{ mode = "verify"; worker = "release-bot" } | Out-Null
        }
        $final = Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-green/finalize" -Body @{ worker = "release-bot"; rerun_required = $true }
        Write-Host "  finalized scope-demo-green: $($final.status)" -ForegroundColor DarkGray
    } catch {
        Write-Host "  finalize scope-demo-green: $($_.Exception.Message)" -ForegroundColor Yellow
    }
}

# ---------------------------------------------------------------------------
# 4. A scope whose gate is blocked by the security policy.
# ---------------------------------------------------------------------------
$blocked = @{
    scope_id = "scope-demo-blocked"
    title = "A gate the sandbox refuses"
    request = "The smoke command runs and exits zero."
    mode = "normal"
    requirements = @(
        @{
            requirement_id = "req-smoke"
            intent = "The smoke command runs and exits zero"
            observable = "cargo --version exits 0"
            mandatory = $true
            task_id = "task-smoke"
            gate_ids = @("gate-command")
        }
    )
    tasks = @(
        @{ task_id = "task-smoke"; title = "Run the smoke command"; objective = "Prove the toolchain answers."; state = "waiting" }
    )
    gates = @(
        @{
            gate_id = "gate-command"
            title = "cargo --version exits zero"
            task_id = "task-smoke"
            check_ref = "command.run"
            parameters = @{ argv = @("cargo", "--version") }
            expectation = @{ exit_code = 0 }
            required = $true
        }
    )
}

New-DemoScope -ScopeId "scope-demo-blocked" -Body $blocked | Out-Null
$blockedScope = Get-ScopeOrNull -ScopeId "scope-demo-blocked"
if ($blockedScope -and $blockedScope.scope.status -in @("planning", "draft")) {
    try {
        Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-blocked/start" -Body @{} | Out-Null
        $verify = Invoke-Api -Method POST -Path "/api/completion/scopes/scope-demo-blocked/tasks/task-smoke/verify" -Body @{ mode = "verify"; worker = "smoke-bot" }
        Write-Host "  scope-demo-blocked: $($verify.blocked | ConvertTo-Json -Compress)" -ForegroundColor DarkGray
    } catch {
        Write-Host "  verify scope-demo-blocked: $($_.Exception.Message)" -ForegroundColor Yellow
    }
}

# ---------------------------------------------------------------------------
# 5. A refused plan, persisted with its findings for the UI to explain.
# ---------------------------------------------------------------------------
$refused = @{
    scope_id = "scope-demo-refused"
    title = "A plan the contract cannot accept"
    request = "This plan deliberately omits the observable and the gate a mandatory requirement needs."
    mode = "normal"
    requirements = @(
        @{
            requirement_id = "req-vague"
            intent = "Do better"
            mandatory = $true
            task_id = "task-vague"
        }
    )
    tasks = @(
        @{ task_id = "task-vague"; title = "Improve things"; objective = "Unclear on purpose."; state = "waiting" }
    )
    gates = @()
}

if (-not (Get-ScopeOrNull -ScopeId "scope-demo-refused")) {
    try {
        Invoke-Api -Method POST -Path "/api/completion/scopes" -Body $refused | Out-Null
        Write-Host "  created scope-demo-refused (unexpectedly accepted)" -ForegroundColor Yellow
    } catch {
        # 422 is the expected answer; the scope is persisted with its findings.
        Write-Host "  scope-demo-refused refused as designed" -ForegroundColor DarkGray
    }
} else {
    Write-Host "  scope-demo-refused already exists - leaving it alone" -ForegroundColor DarkGray
}

Write-Host ""
Write-Host "Seeded scopes:" -ForegroundColor Cyan
$list = Invoke-Api -Method GET -Path "/api/completion/scopes?limit=50"
foreach ($scope in $list.scopes) {
    Write-Host ("  {0,-22} {1,-12} {2}" -f $scope.scope_id, $scope.status, $scope.title)
}
