<#
.SYNOPSIS
A standalone synthetic desktop application for the realtime acceptance test.

.DESCRIPTION
Opens exactly one WinForms window titled "Phoenix Synthetic Fixture" with a
"Wrap lines" CheckBox, a TextBox, a fake "Send" Button, two controls sharing one
label, a draggable panel and a visible counter. Every state change is written as
JSON to -StatePath: wrap_lines, wrap_changes, send_clicks, drag_x, the CheckBox
screen rectangle and the window bounds. The app exits when -StopPath appears or
after -LifetimeSeconds, and it never interacts with any other window.

.PARAMETER StatePath
Path of the JSON state file the app rewrites on every change.

.PARAMETER StopPath
Path whose appearance asks the app to close.

.PARAMETER LifetimeSeconds
Bounded lifetime in seconds after which the app closes by itself.
#>
param(
    [Parameter(Mandatory = $true)][string]$StatePath,
    [Parameter(Mandatory = $true)][string]$StopPath,
    [int]$LifetimeSeconds = 120
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

# Report physical pixels (the scaled display would otherwise virtualize the
# coordinates) so the injected pointer and the driver's capture agree.
Add-Type -Namespace PhoenixSyntheticFixture -Name NativeMethods -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern bool SetProcessDPIAware();
'@
# A host that already pinned an awareness context keeps its own; the
# coordinates stay self-consistent either way because the CheckBox rectangle is
# reported from this same process.
if (-not [PhoenixSyntheticFixture.NativeMethods]::SetProcessDPIAware()) {
    Write-Verbose 'the process already has a DPI awareness context'
}

$script:form = $null
$script:wrapBox = $null
$script:textBox = $null
$script:sendButton = $null
$script:counterLabel = $null
$script:dragPanel = $null
$script:dragOffset = $null
$script:dragStart = 0
$script:wrapChanges = 0
$script:sendClicks = 0
$script:dragX = 0

function Write-FixtureState {
    $checkboxOrigin = $script:wrapBox.PointToScreen([System.Drawing.Point]::new(0, 0))
    $checkboxSize = $script:wrapBox.Size
    $formBounds = $script:form.Bounds
    $state = [ordered]@{
        window_title  = $script:form.Text
        wrap_lines    = [bool]$script:wrapBox.Checked
        wrap_changes  = [int]$script:wrapChanges
        send_clicks   = [int]$script:sendClicks
        drag_x        = [int]$script:dragX
        wrap_checkbox = [ordered]@{
            x      = [int]$checkboxOrigin.X
            y      = [int]$checkboxOrigin.Y
            width  = [int]$checkboxSize.Width
            height = [int]$checkboxSize.Height
        }
        window_bounds = [ordered]@{
            x      = [int]$formBounds.X
            y      = [int]$formBounds.Y
            width  = [int]$formBounds.Width
            height = [int]$formBounds.Height
        }
        written_at    = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    }
    $json = $state | ConvertTo-Json -Depth 5 -Compress
    $temporary = "$StatePath.tmp"
    [System.IO.File]::WriteAllText($temporary, $json)
    if ([System.IO.File]::Exists($StatePath)) {
        [System.IO.File]::Delete($StatePath)
    }
    [System.IO.File]::Move($temporary, $StatePath)
}

function Update-Counter {
    $script:counterLabel.Text = "wrap changes: $script:wrapChanges | send clicks: $script:sendClicks | drag x: $script:dragX"
}

# --- the single fixture window -------------------------------------------
$script:form = New-Object System.Windows.Forms.Form
$script:form.Text = 'Phoenix Synthetic Fixture'
$script:form.ClientSize = New-Object System.Drawing.Size(420, 260)
$script:form.StartPosition = 'CenterScreen'
$script:form.FormBorderStyle = 'FixedSingle'
$script:form.MaximizeBox = $false
$script:form.MinimizeBox = $false

$script:wrapBox = New-Object System.Windows.Forms.CheckBox
$script:wrapBox.Text = 'Wrap lines'
$script:wrapBox.AutoSize = $true
$script:wrapBox.Location = New-Object System.Drawing.Point(24, 20)
$script:wrapBox.Add_CheckedChanged({
    $script:wrapChanges++
    Update-Counter
    Write-FixtureState
})
$script:form.Controls.Add($script:wrapBox)

$script:textBox = New-Object System.Windows.Forms.TextBox
$script:textBox.Multiline = $true
$script:textBox.ScrollBars = 'Vertical'
$script:textBox.Location = New-Object System.Drawing.Point(24, 52)
$script:textBox.Size = New-Object System.Drawing.Size(250, 80)
$script:textBox.Text = 'Synthetic text goes here.'
$script:form.Controls.Add($script:textBox)

$script:sendButton = New-Object System.Windows.Forms.Button
$script:sendButton.Text = 'Send'
$script:sendButton.Location = New-Object System.Drawing.Point(300, 52)
$script:sendButton.Size = New-Object System.Drawing.Size(90, 28)
$script:sendButton.Add_Click({
    $script:sendClicks++
    Update-Counter
    Write-FixtureState
})
$script:form.Controls.Add($script:sendButton)

# Two controls share one label so grounding meets a genuine duplicate.
$firstStatus = New-Object System.Windows.Forms.Label
$firstStatus.Text = 'Status'
$firstStatus.AutoSize = $true
$firstStatus.Location = New-Object System.Drawing.Point(300, 96)
$script:form.Controls.Add($firstStatus)

$secondStatus = New-Object System.Windows.Forms.Label
$secondStatus.Text = 'Status'
$secondStatus.AutoSize = $true
$secondStatus.Location = New-Object System.Drawing.Point(300, 120)
$script:form.Controls.Add($secondStatus)

$script:dragPanel = New-Object System.Windows.Forms.Panel
$script:dragPanel.BorderStyle = 'FixedSingle'
$script:dragPanel.Location = New-Object System.Drawing.Point(24, 150)
$script:dragPanel.Size = New-Object System.Drawing.Size(140, 48)
$dragHandle = New-Object System.Windows.Forms.Label
$dragHandle.Text = 'Drag me'
$dragHandle.Dock = 'Fill'
$dragHandle.TextAlign = 'MiddleCenter'
$script:dragPanel.Controls.Add($dragHandle)
$script:dragPanel.Add_MouseDown({
    $script:dragOffset = $_.X
    $script:dragStart = $script:dragPanel.Left
    $script:dragPanel.Capture = $true
})
$script:dragPanel.Add_MouseMove({
    if ($null -ne $script:dragOffset) {
        $target = $script:dragStart + ($_.X - $script:dragOffset)
        $script:dragPanel.Left = [Math]::Max(4, [Math]::Min(260, $target))
        $script:dragX = $script:dragPanel.Left
        Update-Counter
    }
})
$script:dragPanel.Add_MouseUp({
    $script:dragOffset = $null
    $script:dragPanel.Capture = $false
    Write-FixtureState
})
$script:form.Controls.Add($script:dragPanel)

$script:counterLabel = New-Object System.Windows.Forms.Label
$script:counterLabel.AutoSize = $true
$script:counterLabel.Location = New-Object System.Drawing.Point(24, 212)
$script:counterLabel.Text = 'wrap changes: 0 | send clicks: 0 | drag x: 0'
$script:form.Controls.Add($script:counterLabel)

$startedAt = Get-Date
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 250
$timer.Add_Tick({
    if ([System.IO.File]::Exists($StopPath)) {
        $script:form.Close()
    }
    elseif (((Get-Date) - $startedAt).TotalSeconds -ge $LifetimeSeconds) {
        $script:form.Close()
    }
})
$timer.Start()

$script:form.Add_Shown({
    $script:form.Activate()
    $script:form.TopMost = $true
    $script:form.TopMost = $false
    $script:form.Activate()
    Update-Counter
    Write-FixtureState
})

[System.Windows.Forms.Application]::Run($script:form)
$timer.Stop()
exit 0
