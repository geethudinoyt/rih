# install-d.ps1 - self-contained Rust dev toolchain on D:, no admin required.
#
#   .\install-d.ps1
#
# Puts CARGO_HOME / RUSTUP_HOME on D:\games\rih-dev so C: stays clean, uses
# MinGit if a machine-wide Git install is not possible, and writes a report to
# D:\games\rih-dev\setup\install-report.txt
[CmdletBinding()]
param(
    [string]$Root = 'D:\games\rih-dev'
)

$ErrorActionPreference = 'Continue'
$ProgressPreference    = 'SilentlyContinue'

$Setup = Join-Path $Root 'setup'
$Report = Join-Path $Setup 'install-report.txt'
New-Item -ItemType Directory -Force -Path $Root, $Setup | Out-Null
function Log($m) {
    $line = "[{0}] {1}" -f (Get-Date -Format 'HH:mm:ss'), $m
    Write-Host $line
    Add-Content -Path $Report -Value $line
}
Set-Content -Path $Report -Value '' -Force

function Have($exe) { $null -ne (Get-Command $exe -ErrorAction SilentlyContinue) }

Log "root: $Root"

# ---------------------------------------------------------------- Rust (D:)
$env:CARGO_HOME  = Join-Path $Root '.cargo'
$env:RUSTUP_HOME = Join-Path $Root '.rustup'
[Environment]::SetEnvironmentVariable('CARGO_HOME',  $env:CARGO_HOME,  'User')
[Environment]::SetEnvironmentVariable('RUSTUP_HOME', $env:RUSTUP_HOME, 'User')
Log "CARGO_HOME=$env:CARGO_HOME"
Log "RUSTUP_HOME=$env:RUSTUP_HOME"

$rustupInit = Join-Path $Setup 'rustup-init.exe'
if (-not (Test-Path $rustupInit)) {
    Log 'downloading rustup-init.exe'
    try {
        Invoke-WebRequest -Uri 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' -OutFile $rustupInit -UseBasicParsing
    } catch {
        Log "DOWNLOAD FAILED: $($_.Exception.Message)"
    }
}
if (Test-Path $rustupInit) {
    Log 'running rustup-init (minimal, no PATH changes)'
    & $rustupInit -y --default-toolchain stable --profile minimal --no-modify-path 2>&1 |
        ForEach-Object { Log "  rustup: $_" }
    Log "rustup-init exit: $LASTEXITCODE"
} else {
    Log 'rustup-init unavailable - Rust not installed'
}

$cargoBin = Join-Path $Root '.cargo\bin'
if (Test-Path $cargoBin) {
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($userPath -notlike "*$cargoBin*") {
        [Environment]::SetEnvironmentVariable('Path', "$userPath;$cargoBin", 'User')
        Log "added to user PATH: $cargoBin"
    }
    $env:Path = "$env:Path;$cargoBin"
    $env:Path = "$env:Path;C:\Program Files\Git\cmd"
}

# ---------------------------------------------------------------- Git
if (Have git) {
    Log "git already present: $(git --version)"
} else {
    Log 'git missing - trying winget (may need UAC)'
    winget install --id Git.Git --exact --silent `
        --accept-package-agreements --accept-source-agreements --disable-interactivity 2>&1 |
        ForEach-Object { Log "  winget: $_" }
    $env:Path = "$env:Path;C:\Program Files\Git\cmd"

    if (-not (Have git)) {
        Log 'winget did not deliver git - falling back to MinGit (portable, no admin)'
        $minGitDir = Join-Path $Root '.mingit'
        try {
            $rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/git-for-windows/git/releases/latest' `
                -Headers @{ 'User-Agent' = 'rih-install' }
            $asset = $rel.assets | Where-Object { $_.name -like 'MinGit-*-64-bit.zip' } | Select-Object -First 1
            if (-not $asset) { throw 'no MinGit asset in latest release' }
            Log "MinGit asset: $($asset.name)"
            $zip = Join-Path $Setup $asset.name
            if (-not (Test-Path $zip)) {
                Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zip -UseBasicParsing
            }
            if (Test-Path $minGitDir) { Remove-Item $minGitDir -Recurse -Force }
            Expand-Archive -Path $zip -DestinationPath $minGitDir -Force
            $mgCmd = Join-Path $minGitDir 'cmd'
            $env:Path = "$mgCmd;$env:Path"
            $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
            if ($userPath -notlike "*$mgCmd*") {
                [Environment]::SetEnvironmentVariable('Path', "$userPath;$mgCmd", 'User')
            }
            Log "MinGit extracted -> $minGitDir"
        } catch {
            Log "MINGIT FAILED: $($_.Exception.Message)"
        }
    }
}

# ---------------------------------------------------------------- wasm target
if (Test-Path (Join-Path $cargoBin 'rustup.exe')) {
    Log 'adding wasm32-unknown-unknown'
    & (Join-Path $cargoBin 'rustup.exe') target add wasm32-unknown-unknown 2>&1 |
        ForEach-Object { Log "  target: $_" }
}

# ---------------------------------------------------------------- verify
Log '--- versions ---'
foreach ($c in @('git --version', 'cargo --version', 'rustc --version', 'rustup --version')) {
    $out = cmd /c "$c 2>&1"
    Log ("{0,-18} {1}" -f $c.Split(' ')[0], ($out -join ' '))
}
if (Test-Path (Join-Path $cargoBin 'rustup.exe')) {
    $t = cmd /c "`"$(Join-Path $cargoBin 'rustup.exe')`" target list --installed 2>&1"
    Log ("targets: " + ($t -join ', '))
}
Log '--- disk ---'
Get-PSDrive -PSProvider FileSystem | Where-Object Name -in @('C','D') |
    ForEach-Object { Log ("{0}: {1} GB free" -f $_.Name, [math]::Round($_.Free/1GB,1)) }
Log 'DONE'
