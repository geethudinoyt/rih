# gate.ps1 - run the RIH quality gate locally, print a short verdict.
param(
    [string]$Repo   = 'D:\games\rih-dev\rih',
    [string]$Target = 'D:\games\rih-dev\target',
    [string]$Log    = 'D:\games\rih-dev\gate.log',
    [switch]$Quick            # skip the full test suite
)

$ErrorActionPreference = 'Continue'
$env:Path = "D:\games\rih-dev\.cargo\bin;C:\Program Files\Git\cmd;" + $env:Path
$env:CARGO_HOME = 'D:\games\rih-dev\.cargo'
$env:RUSTUP_HOME = 'D:\games\rih-dev\.rustup'
$env:CARGO_TARGET_DIR = $Target
$env:CARGO_TERM_COLOR = 'never'
$env:RUST_BACKTRACE = '1'

Set-Location $Repo
Set-Content -Path $Log -Value '' -Force

$results = @()
function Step([string]$Name, [string]$Cmd) {
    $t0 = Get-Date
    $out = cmd /c "$Cmd 2>&1"
    $code = $LASTEXITCODE
    $sec = [int]((Get-Date) - $t0).TotalSeconds
    Add-Content -Path $Log -Value "`n===== $Name (exit $code, ${sec}s) =====`n$($out -join "`n")"
    $verdict = if ($code -eq 0) { 'PASS' } else { 'FAIL' }
    $script:results += [pscustomobject]@{ Step = $Name; Verdict = $verdict; Sec = $sec }
    Write-Host ("{0}  {1,-34} {2,4}s" -f $verdict, $Name, $sec)
    if ($code -ne 0) {
        Write-Host ("  ---- last 20 lines ----")
        ($out | Select-Object -Last 20) | ForEach-Object { Write-Host "  $_" }
    }
}

Write-Host "repo: $Repo"
git rev-parse --abbrev-ref HEAD
git log -1 --format='HEAD %h %ad %s' --date=short
Write-Host ''

Step 'rustfmt'        'cargo fmt --all -- --check'
Step 'clippy'         'cargo clippy --workspace --all-targets -- -D warnings'
if (-not $Quick) { Step 'test-workspace' 'cargo test --workspace' }
Step 'wasm-check'     'cargo check -p rih-web --target wasm32-unknown-unknown'

Write-Host ''
$fail = @($results | Where-Object Verdict -eq 'FAIL').Count
if ($fail -eq 0) { Write-Host 'GATE GREEN' -ForegroundColor Green }
else { Write-Host "GATE RED ($fail step(s) failed) - full log: $Log" -ForegroundColor Red }
