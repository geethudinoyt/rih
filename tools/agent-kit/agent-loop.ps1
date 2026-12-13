# agent-loop.ps1 - turn compiler output into the arena's next prompt.
#
# The arena can write code but cannot compile it. This machine can compile but
# is the expensive one. This script closes the gap:
#
#   * merge every green agent/* branch
#   * for a red one, print a ready-to-send prompt built from the real rustc
#     errors, so the model iterates against ground truth instead of guessing
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File tools\agent-kit\agent-loop.ps1
#   powershell ... -Branch agent/batch1     # one branch only
#
# Output: merges what is green, writes .\next-prompt.txt for what is red.
[CmdletBinding()]
param(
    [string]$Repo = 'D:\games\rih-dev\rih',
    [string]$Branch = '',
    [string]$Gate = "$PSScriptRoot\gate.ps1",
    [int]$MaxErrors = 6
)

$ErrorActionPreference = 'Continue'
$env:Path = "D:\games\rih-dev\.cargo\bin;C:\Program Files\Git\cmd;" + $env:Path
$env:CARGO_HOME = 'D:\games\rih-dev\.cargo'
$env:RUSTUP_HOME = 'D:\games\rih-dev\.rustup'
$env:CARGO_TARGET_DIR = 'D:\games\rih-dev\target'

Push-Location $Repo
try {
    git fetch origin --prune 2>&1 | Out-Null

    $targets = if ($Branch) { @($Branch) } else {
        git for-each-ref --format='%(refname:short)' 'refs/remotes/origin/agent/*' |
            ForEach-Object { $_ -replace '^origin/', '' }
    }
    if (-not $targets) {
        Write-Host 'agent-loop: no agent branches'
        return
    }

    $red = @()
    foreach ($name in $targets) {
        Write-Host "agent-loop: $name"
        git checkout -q -f -B $name "origin/$name" 2>&1 | Out-Null
        $rebase = git rebase origin/main 2>&1 | Out-String
        if ($LASTEXITCODE -ne 0) {
            git rebase --abort 2>&1 | Out-Null
            $red += [pscustomobject]@{ Branch = $name; Kind = 'rebase'; Detail = $rebase }
            Write-Host "  CONFLICT (skipped, not merged)"
            git checkout -q -f main
            continue
        }

        $log = & powershell -NoProfile -ExecutionPolicy Bypass -File $Gate 2>&1 | Out-String
        $code = $LASTEXITCODE
        if ($code -eq 0) {
            git checkout -q main
            git merge --ff-only $name 2>&1 | Out-Null
            if ($LASTEXITCODE -eq 0) {
                git push origin main 2>&1 | Out-Null
                git push origin --delete $name 2>&1 | Out-Null
                Write-Host "  MERGED"
            } else {
                $red += [pscustomobject]@{ Branch = $name; Kind = 'merge'; Detail = $log }
                Write-Host "  MERGE FAILED"
            }
        } else {
            $red += [pscustomobject]@{ Branch = $name; Kind = 'gate'; Detail = $log }
            Write-Host "  RED (not merged)"
        }
        git checkout -q -f main
    }

    if ($red.Count -eq 0) {
        Write-Host 'agent-loop: all green, nothing to send'
        return
    }

    # Build one prompt from real compiler output. Errors only, no prose: the
    # model needs file:line and the exact message, not a summary of them.
    $lines = @()
    $lines += 'git fetch origin --prune && git reset --hard origin/main && bash tools/agent-kit/sandbox-boot.sh'
    $lines += ''
    $lines += 'The gate on your branch failed on a real build. Fix exactly these, one commit per item, then push the same branch.'
    $lines += ''
    foreach ($item in $red) {
        if ($item.Kind -eq 'rebase') {
            $lines += "## $($item.Branch): CONFLICT against main"
            $lines += 'Rebase, resolve the conflicts by keeping the behaviour main already has, and do not reintroduce deleted files.'
            $lines += ''
            continue
        }
        $lines += "## $($item.Branch)"
        $matches = ($item.Detail -split "`n") |
            Where-Object { $_ -match '^(error|error\[|warning: unused|FAIL\s|  Diff in|.*panicked)' } |
            Select-Object -First $MaxErrors
        if (-not $matches) {
            $matches = ($item.Detail -split "`n") | Select-Object -Last $MaxErrors
        }
        $lines += $matches
        $lines += ''
    }
    $lines += 'Rules: no new dependencies, no line over 100 characters, never push to main, report <=8 lines.'
    $text = $lines -join "`n"
    $out = Join-Path $Repo 'next-prompt.txt'
    Set-Content -Path $out -Value $text -Encoding utf8
    Write-Host "agent-loop: wrote $out ($($red.Count) branch(es) need work)"
    Write-Host '-------------------- prompt --------------------'
    Write-Host $text
} finally {
    git checkout -q -f main 2>&1 | Out-Null
    Pop-Location
}
