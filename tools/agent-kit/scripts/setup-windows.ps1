# setup-windows.ps1 - make this Windows box able to build RIH locally.
#
#   .\setup-windows.ps1              install Git, Rust, gh, wasm32 target, verify
#   .\setup-windows.ps1 -Check       verify only, install nothing
#   .\setup-windows.ps1 -WithWasmBindgen   also install wasm-bindgen-cli (slow)
#
# Needs: winget (App Installer). Run in a normal shell, not elevated, unless
# winget asks for it.
[CmdletBinding()]
param(
    [switch]$Check,
    [switch]$WithWasmBindgen
)

$ErrorActionPreference = 'Stop'
function Say($m) { Write-Host "==> $m" -ForegroundColor Cyan }
function Ok($m)  { Write-Host "  ok  $m" -ForegroundColor Green }
function Bad($m) { Write-Host "  !!  $m" -ForegroundColor Red }

function Update-EnvPath {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user    = [Environment]::GetEnvironmentVariable('Path', 'User')
    $env:Path = "$machine;$user"
}

function Have($exe) { $null -ne (Get-Command $exe -ErrorAction SilentlyContinue) }

function Install-Winget($id, $label) {
    if ($Check) { Bad "$label missing (install skipped: -Check)"; return }
    Say "installing $label ($id)"
    winget install --id $id --exact --silent `
        --accept-package-agreements --accept-source-agreements --disable-interactivity
    if ($LASTEXITCODE -ne 0) { Bad "winget failed for $id (exit $LASTEXITCODE)" }
    Update-EnvPath
}

Say 'checking toolchain'

if (-not (Have git)) {
    Install-Winget 'Git.Git' 'Git'
}
if (-not (Have cargo)) {
    Install-Winget 'Rustlang.Rustup' 'Rust (rustup)'
    Update-EnvPath
}
if (-not (Have gh)) {
    Install-Winget 'GitHub.cli' 'GitHub CLI'
}

Update-EnvPath

if (-not $Check) {
    Say 'configuring Rust'
    rustup default stable
    rustup target add wasm32-unknown-unknown

    if ($WithWasmBindgen -and -not (Have wasm-bindgen)) {
        Say 'installing wasm-bindgen-cli (this takes a few minutes)'
        cargo install wasm-bindgen-cli --locked
    }
}

Say 'versions'
$report = @(
    @{ Name = 'git';   Cmd = { git --version } },
    @{ Name = 'cargo'; Cmd = { cargo --version } },
    @{ Name = 'rustc'; Cmd = { rustc --version } },
    @{ Name = 'gh';    Cmd = { gh --version | Select-Object -First 1 } },
    @{ Name = 'wasm-bindgen'; Cmd = { wasm-bindgen --version } }
)
$missing = @()
foreach ($r in $report) {
    try {
        $v = & $r.Cmd 2>$null
        if ($LASTEXITCODE -ne 0 -or -not $v) { throw }
        Ok ("{0,-13} {1}" -f $r.Name, $v)
    } catch {
        $missing += $r.Name
        Write-Host ("  --  {0,-13} not installed" -f $r.Name) -ForegroundColor DarkGray
    }
}

if (Have rustup) {
    $targets = rustup target list --installed
    if ($targets -match 'wasm32-unknown-unknown') { Ok 'wasm32-unknown-unknown target present' }
    else { Bad 'wasm32-unknown-unknown target missing: rustup target add wasm32-unknown-unknown' }
}

Write-Host ''
if ($missing.Count -eq 0) {
    Write-Host 'Toolchain ready. Clone and build:' -ForegroundColor Green
    Write-Host '  git clone https://github.com/geethudinoyt/rih.git'
    Write-Host '  cd rih'
    Write-Host '  $env:CARGO_TARGET_DIR = "$env:TEMP\rih-target"   # keep the repo small'
    Write-Host '  cargo run -p rih-desktop --example basic'
} else {
    Write-Host ("Missing: " + ($missing -join ', ')) -ForegroundColor Yellow
    Write-Host 'Open a NEW terminal (PATH changed) and run this script again with -Check.'
}
