# bootstrap.ps1 - rebuild this dev machine from zero after an OS reinstall.
#
#   powershell -ExecutionPolicy Bypass -File tools\agent-kit\scripts\bootstrap.ps1
#
# Does, in order:
#   1. Rust + Git on D:\games\rih-dev (no admin needed, C: untouched)
#   2. clone (or fast-forward) the private repo  -> needs one GitHub login
#   3. put cargo's target dir outside the repo
#   4. run the quality gate so you know the baseline is green
#
# Nothing here contains a secret. The GitHub login is a browser prompt.
[CmdletBinding()]
param(
    [string]$Root = 'D:\games\rih-dev',
    [string]$Repo = 'https://github.com/geethudinoyt/rih.git',
    [switch]$SkipGate
)

$ErrorActionPreference = 'Continue'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

Write-Host '=== 1/4  toolchain ===' -ForegroundColor Cyan
& (Join-Path $here 'install-d.ps1') -Root $Root

$env:Path           = "$Root\.cargo\bin;C:\Program Files\Git\cmd;$Root\.mingit\cmd;" + $env:Path
$env:CARGO_HOME     = "$Root\.cargo"
$env:RUSTUP_HOME    = "$Root\.rustup"
$env:CARGO_TARGET_DIR = "$Root\target"

Write-Host '=== 2/4  repository ===' -ForegroundColor Cyan
$repoDir = Join-Path $Root 'rih'
if (Test-Path (Join-Path $repoDir '.git')) {
    git -C $repoDir fetch --prune origin
    git -C $repoDir checkout main
    git -C $repoDir pull --ff-only
} else {
    Write-Host 'A GitHub sign-in window may open. Approve it once; Windows remembers it.' -ForegroundColor Yellow
    git clone $Repo $repoDir
}
if (-not (Test-Path (Join-Path $repoDir '.git'))) {
    Write-Host 'Clone failed - the repo is private, so authentication is required.' -ForegroundColor Red
    exit 1
}

Write-Host '=== 3/4  configuration ===' -ForegroundColor Cyan
git -C $repoDir config user.name  | Out-Null
git -C $repoDir config --global core.autocrlf false
[Environment]::SetEnvironmentVariable('CARGO_TARGET_DIR', "$Root\target", 'User')
Write-Host "CARGO_TARGET_DIR = $Root\target (outside the repo)"
git -C $repoDir log -3 --oneline

if (-not $SkipGate) {
    Write-Host '=== 4/4  gate ===' -ForegroundColor Cyan
    & (Join-Path $here 'gate.ps1') -Repo $repoDir -Target "$Root\target"
} else {
    Write-Host '=== 4/4  gate skipped ===' -ForegroundColor Yellow
}

Write-Host ''
Write-Host 'Next: read docs/STATUS.md and docs/BACKLOG.md, then work the first unchecked item.' -ForegroundColor Green
