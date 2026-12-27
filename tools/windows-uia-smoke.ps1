# Windows UI Automation check for the RIH desktop AccessKit bridge.
#
# Launches a RIH desktop example (default: the `basic` example binary) in a real
# window, finds the window through Windows UI Automation (the same API NVDA and
# Narrator consume), asserts the semantic widgets are exposed with their names,
# then invokes the button through InvokePattern and sets the text field through
# ValuePattern. Those actions must travel AccessKit -> DesktopRunner -> UiApp
# and show up as the example's stdout lines.
#
# Build first, e.g.:
#   cargo build -p rih-desktop --example basic
# Run:
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools/windows-uia-smoke.ps1 `
#     -ExePath D:/path/to/target/debug/examples/basic.exe
#
# Exit codes: 0 = all checks passed, 1 = a check failed, 2 = could not run.
param(
    [string]$ExePath = "$PSScriptRoot\..\target\debug\examples\basic.exe",
    [string]$WindowTitle = "RIH Desktop Example",
    [switch]$KeepOpen
)

$ErrorActionPreference = "Stop"

function Fail([string]$message, [int]$code = 1) {
    Write-Output "FAIL: $message"
    exit $code
}

if (-not (Test-Path -LiteralPath $ExePath)) {
    Fail "example binary not found: $ExePath (build with: cargo build -p rih-desktop --example basic)" 2
}

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("rih-uia-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $work | Out-Null
$stdout = Join-Path $work "stdout.txt"
$stderr = Join-Path $work "stderr.txt"

$process = Start-Process -FilePath $ExePath -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
try {
    $window = $null
    for ($i = 0; $i -lt 80 -and -not $window; $i++) {
        Start-Sleep -Milliseconds 250
        if ($process.HasExited) { break }
        $condition = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::NameProperty, $WindowTitle)
        $window = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
            [System.Windows.Automation.TreeScope]::Children, $condition)
    }
    if (-not $window) {
        $err = if (Test-Path $stderr) { (Get-Content $stderr -ErrorAction SilentlyContinue | Select-Object -First 5) -join "`n" } else { "" }
        Fail "window '$WindowTitle' not found via UIA (exited=$($process.HasExited)) $err"
    }

    # AccessKit publishes the tree asynchronously after the window appears.
    $elements = $null
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 250
        $elements = $window.FindAll(
            [System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)
        if ($elements.Count -ge 2) { break }
    }

    $button = $null
    $edit = $null
    foreach ($element in $elements) {
        $type = $element.Current.ControlType.ProgrammaticName
        $name = $element.Current.Name
        $rect = $element.Current.BoundingRectangle
        $patterns = ($element.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -join ","
        Write-Output ("node: {0} name='{1}' rect=[{2},{3},{4},{5}] patterns=[{6}]" -f `
            $type, $name, [int]$rect.X, [int]$rect.Y, [int]$rect.Width, [int]$rect.Height, $patterns)
        if ($type -eq "ControlType.Button" -and $name -eq "Click or press Enter") { $button = $element }
        if ($type -eq "ControlType.Edit" -and $name -eq "Message") { $edit = $element }
    }
    if (-not $button) { Fail "Button 'Click or press Enter' not exposed via UIA" }
    if (-not $edit) { Fail "Edit 'Message' not exposed via UIA" }

    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    Start-Sleep -Milliseconds 600
    $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue("Ada")
    Start-Sleep -Milliseconds 900

    $output = if (Test-Path $stdout) { (Get-Content $stdout -ErrorAction SilentlyContinue) -join "`n" } else { "" }
    Write-Output ("stdout: " + ($output -replace "`n", " | "))
    if ($output -notmatch "RIH desktop button activated") {
        Fail "InvokePattern on the button did not reach UiApp (expected stdout 'RIH desktop button activated')"
    }
    if ($output -notmatch "message: Ada") {
        Fail "ValuePattern.SetValue did not reach the TextField on_change (expected stdout 'message: Ada')"
    }
    Write-Output "PASS: UIA exposed the RIH window, Edit 'Message' and Button 'Click or press Enter'; InvokePattern + ValuePattern reached UiApp"
    exit 0
}
finally {
    if (-not $KeepOpen -and $process -and -not $process.HasExited) {
        $process | Stop-Process -Force
    }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
