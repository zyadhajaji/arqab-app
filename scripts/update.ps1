# Pulls the latest Arqab, rebuilds it and restarts the background service if you use one.
# In PowerShell, from the arqab folder:
#   .\scripts\update.ps1            update
#   .\scripts\update.ps1 -WhatIf    only print what would be done
# It builds the same way install.ps1 did: if you installed with -DataDir, it finds
# that folder from ARQAB_HOME. Your settings, skills and chats are never touched.
[CmdletBinding(SupportsShouldProcess = $true)]
param()
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$TaskName = "Arqab"
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Write-Host "Git is required: winget install Git.Git"; exit 1 }

if ($PSCmdlet.ShouldProcess((Get-Location).Path, "git pull --ff-only")) {
  & git pull --ff-only
  if ($LASTEXITCODE -ne 0) { Write-Host "git pull failed (exit code $LASTEXITCODE). Nothing was rebuilt." -ForegroundColor Red; exit 1 }
}

# The install with -DataDir set ARQAB_HOME to <DataDir>\data and put the program in <DataDir>\bin.
$install = @{ NoSkills = $true } # an update asks nothing and leaves your agents' folders alone
$arqabHome = [Environment]::GetEnvironmentVariable("ARQAB_HOME", "User")
if ($arqabHome) {
  $arqabHome = $arqabHome.TrimEnd('\')
  $parent = Split-Path $arqabHome -Parent
  if ((Split-Path $arqabHome -Leaf) -ieq "data" -and $parent -and (Test-Path (Join-Path $parent "bin\arqab.exe"))) {
    $install["DataDir"] = $parent
  }
}

# Start at login was set up either as a scheduled task or as a Run entry.
$hasTask = [bool](Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue)
$hasRun = [bool](Get-ItemProperty -Path $RunKey -Name $TaskName -ErrorAction SilentlyContinue)
if ($hasTask -or $hasRun) { $install["Service"] = $true }

# install.ps1 stops the running copy, builds, and starts it again. It is run
# after the pull, so a newer version of it is the one that runs.
$global:LASTEXITCODE = 0
& (Join-Path $PSScriptRoot "install.ps1") @install -WhatIf:$WhatIfPreference
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
