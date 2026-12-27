# Installs Arqab on Windows. In PowerShell, from the arqab folder:
#   .\scripts\install.ps1                      install or upgrade the `arqab` command
#   .\scripts\install.ps1 -Service             also start it automatically when you log in
#   .\scripts\install.ps1 -DataDir D:\ArqabData   keep the program, settings, index, skills
#                                              and archive in that folder, and build there too
#   .\scripts\install.ps1 -GccDir <folder>     where gcc.exe is, when it is not on PATH
#                                              (or set ARQAB_GCC_DIR once)
#   .\scripts\install.ps1 -LinkSkills | -NoSkills   answer the question about your
#                                              agents' skill folders beforehand
#   .\scripts\install.ps1 ... -WhatIf          only print what would be done
# Skill links work without Developer Mode or an admin shell: Arqab makes a
# symlink when Windows allows it and a junction otherwise.
[CmdletBinding(SupportsShouldProcess = $true)]
param(
  [string]$DataDir,
  [string]$GccDir = $env:ARQAB_GCC_DIR,
  [switch]$Service,
  [switch]$LinkSkills,
  [switch]$NoSkills
)
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$TaskName = "Arqab"
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

function Stop-Install([string]$Message) {
  Write-Host $Message -ForegroundColor Red
  exit 1
}

# The folder that holds gcc.exe: the one given, or the usual MinGW-w64 places on any local drive.
function Find-Gcc([string]$Given) {
  if ($Given) {
    foreach ($dir in @($Given, (Join-Path $Given "bin"))) {
      if (Test-Path -LiteralPath (Join-Path $dir "gcc.exe")) { return $dir }
    }
    Stop-Install "There is no gcc.exe in $Given (from -GccDir or ARQAB_GCC_DIR)."
  }
  foreach ($drive in [IO.DriveInfo]::GetDrives()) {
    if ($drive.DriveType -ne "Fixed" -or -not $drive.IsReady) { continue }
    foreach ($place in @("mingw64\bin", "Tools\mingw64\bin", "msys64\mingw64\bin", "msys64\ucrt64\bin")) {
      $dir = Join-Path $drive.Name $place
      if (Test-Path -LiteralPath (Join-Path $dir "gcc.exe")) { return $dir }
    }
  }
  return ""
}

# Runs $Do, or with -WhatIf only says what it would do.
function Invoke-Step([string]$Target, [string]$Action, [scriptblock]$Do) {
  if ($PSCmdlet.ShouldProcess($Target, $Action)) { & $Do }
}

# $ErrorActionPreference does not catch a failing program, so check each one.
function Assert-ExitCode([string]$What) {
  if ($LASTEXITCODE -ne 0) { Stop-Install "$What failed (exit code $LASTEXITCODE)." }
}

function Test-SameDrive([string]$Path, [string]$Other) {
  if (-not $Path) { return $false }
  try { return [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($Path)) -ieq [IO.Path]::GetPathRoot($Other) } catch { return $false }
}

# ---- Checks -----------------------------------------------------------------

if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Stop-Install "Install Git first: winget install Git.Git" }
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
  Stop-Install "Install Rust first: winget install Rustlang.Rustup  (then open a new PowerShell and run this again)"
}

# Environment for the build only; it is put back afterwards.
$buildEnv = @{}

# The GNU toolchain builds SQLite with gcc; without it the build fails late.
$toolchain = ""
if (Get-Command rustup -ErrorAction SilentlyContinue) {
  $toolchain = (& rustup show active-toolchain | Out-String).Trim()
  if ($LASTEXITCODE -ne 0) { $toolchain = "" }
}
if ($toolchain -match "-gnu") {
  if ($GccDir -or -not (Get-Command gcc -ErrorAction SilentlyContinue)) {
    $gccFolder = Find-Gcc $GccDir
    if ($gccFolder) {
      $buildEnv["PATH"] = "$gccFolder;$env:PATH"
      Write-Host "Using gcc from $gccFolder for this build."
    } else {
      Stop-Install ("Rust is set to the GNU toolchain ($toolchain), which needs gcc to build SQLite.`n" +
        "gcc was not found. Install MinGW-w64 and add its bin folder to PATH, or name that folder with -GccDir,`n" +
        "or switch toolchains with: rustup default stable-msvc")
    }
  }
}

if ($DataDir) {
  $DataDir = [IO.Path]::GetFullPath($DataDir).TrimEnd('\')
  if ($DataDir.StartsWith("\\")) { Stop-Install "-DataDir must be on a local drive, not a network folder: $DataDir" }
  if ($DataDir.Length -le 2) { Stop-Install "-DataDir must be a folder, not a whole drive (for example D:\ArqabData)." }
  $bin = Join-Path $DataDir "bin\arqab.exe"
  $homeDir = Join-Path $DataDir "data"
  $homeArgs = @("--home", $homeDir)
} else {
  $cargoBin = if ($env:CARGO_INSTALL_ROOT) { Join-Path $env:CARGO_INSTALL_ROOT "bin" }
    elseif ($env:CARGO_HOME) { Join-Path $env:CARGO_HOME "bin" }
    else { Join-Path $env:USERPROFILE ".cargo\bin" }
  $bin = Join-Path $cargoBin "arqab.exe"
  $homeDir = if ($env:ARQAB_HOME) { $env:ARQAB_HOME } else { Join-Path $env:USERPROFILE ".arqab" }
  $homeArgs = @()
}
$log = Join-Path $homeDir "arqab.log"

# These paths go inside a quoted command line for the background service.
foreach ($p in @($bin, $homeDir)) {
  if ($p -match '["%''`$&^]') { Stop-Install "This path has a character the service command cannot carry (quote, %, &, ^, backtick or dollar sign): $p" }
}

# ---- Data folder ------------------------------------------------------------

if ($DataDir) {
  Invoke-Step $DataDir "Create the data folder" {
    New-Item -ItemType Directory -Force -Path $DataDir, $homeDir | Out-Null
  }
  # The config holds the access token and the archive holds every chat; a folder
  # at the root of a drive is usually open to every account on the PC.
  $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
  Invoke-Step $DataDir "Allow only $env:USERNAME to open it (icacls)" {
    & icacls $DataDir /inheritance:r /grant:r "*${sid}:(OI)(CI)F" | Out-Null
    Assert-ExitCode "icacls on $DataDir"
  }

  # The compiler and linker write a lot; keep that off the system drive.
  if (-not (Test-SameDrive $env:CARGO_TARGET_DIR $DataDir)) { $buildEnv["CARGO_TARGET_DIR"] = Join-Path $DataDir "build\target" }
  if (-not (Test-SameDrive $env:TMP $DataDir)) {
    $buildEnv["TMP"] = Join-Path $DataDir "build\tmp"
    $buildEnv["TEMP"] = $buildEnv["TMP"]
  }
  foreach ($name in @($buildEnv.Keys | Where-Object { $_ -ne "PATH" } | Sort-Object)) { Write-Host "Build uses $name = $($buildEnv[$name])" }
  $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
  if (-not (Test-SameDrive $cargoHome $DataDir)) {
    Write-Host "Note: downloaded crates go to $cargoHome. Set CARGO_HOME to move them if that drive is full."
  }
}

# ---- Stop the running copy --------------------------------------------------

# Windows cannot replace a program that is running.
$task = Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
if ($task) {
  Invoke-Step $TaskName "Stop the scheduled task" { Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue }
}
$running = @(Get-Process -Name arqab -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
  Invoke-Step "arqab.exe ($($running.Count) running)" "Stop it" {
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    $running | Wait-Process -Timeout 15 -ErrorAction SilentlyContinue
  }
}

# ---- Build ------------------------------------------------------------------

$cargoArgs = @("install", "--path", ".", "--locked", "--force")
if ($DataDir) { $cargoArgs += @("--root", $DataDir) }
Invoke-Step "cargo $($cargoArgs -join ' ')" "Build Arqab (the first build takes a few minutes)" {
  Write-Host "Building Arqab (the first build takes a few minutes)..."
  $before = @{}
  foreach ($name in @($buildEnv.Keys)) {
    $before[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
    [Environment]::SetEnvironmentVariable($name, $buildEnv[$name], "Process")
  }
  if ($buildEnv["TMP"]) { New-Item -ItemType Directory -Force -Path $buildEnv["TMP"] | Out-Null }
  try {
    & cargo @cargoArgs
  } finally {
    foreach ($name in @($before.Keys)) { [Environment]::SetEnvironmentVariable($name, $before[$name], "Process") }
  }
  Assert-ExitCode "The build"
  if (-not (Test-Path $bin)) { Stop-Install "The build finished but $bin is missing." }
}

# ---- PATH and ARQAB_HOME ----------------------------------------------------

if ($DataDir) {
  $binDir = Split-Path $bin -Parent
  # Read the PATH as stored, so entries like %USERPROFILE%\bin stay as they are.
  $envKey = Get-Item "HKCU:\Environment"
  $userPath = [string]$envKey.GetValue("Path", "", "DoNotExpandEnvironmentNames")
  $onPath = @($userPath -split ";" | Where-Object { $_.TrimEnd('\') -ieq $binDir }).Count -gt 0
  if (-not $onPath) {
    Invoke-Step "user PATH" "Add $binDir" {
      $kind = if ($userPath) { $envKey.GetValueKind("Path") } else { "ExpandString" }
      $newPath = if ($userPath) { $userPath.TrimEnd(';') + ";" + $binDir } else { $binDir }
      Set-ItemProperty -Path "HKCU:\Environment" -Name "Path" -Value $newPath -Type $kind
    }
  }
  # So a plain `arqab info` in any terminal uses the same settings as the service.
  # Setting it this way also tells running programs that the environment changed.
  Invoke-Step "user variable ARQAB_HOME" "Set it to $homeDir" {
    [Environment]::SetEnvironmentVariable("ARQAB_HOME", $homeDir, "User")
    $env:ARQAB_HOME = $homeDir
  }
}

# ---- First-run setup --------------------------------------------------------

if ($DataDir -and -not (Test-Path (Join-Path $homeDir "config.toml"))) {
  Invoke-Step $DataDir "Write the config with the library, skills and archive in this folder" {
    & $bin @homeArgs init --library $DataDir | Out-Null
    Assert-ExitCode "arqab init"
  }
}

# Your agents' own folders are changed only after a yes.
Write-Host "`nShare skills with your agents? Arqab can link every skill in its skills folder into:"
foreach ($d in @(".claude", ".codex", ".agents")) {
  $agent = Join-Path $env:USERPROFILE $d
  if (Test-Path -LiteralPath $agent) { Write-Host "  $(Join-Path $agent 'skills')" }
}
Write-Host "It adds links, and points an old link with the same name to Arqab's copy. Real folders stay as they are."
$link = [bool]$LinkSkills
if (-not $LinkSkills -and -not $NoSkills -and -not $WhatIfPreference -and -not [Console]::IsInputRedirected) {
  try { $link = (Read-Host "Link them now? [y/N]") -match '^\s*y(es)?\s*$' } catch { $link = $false }
}
if (-not $link) {
  Write-Host "Nothing was linked. To do it later: arqab skills sync"
} else { Invoke-Step "arqab skills sync" "Link the central skills folder into your agents" {
  $json = & $bin @homeArgs skills sync | Out-String
  Assert-ExitCode "arqab skills sync"
  $report = $json | ConvertFrom-Json
  $made = @($report.linked).Count + @($report.fixed).Count
  if ($report.link_kind) {
    Write-Host "Skills: made $made link(s) as a $($report.link_kind); $($report.already_ok) were already in place."
  } else {
    Write-Host "Skills: $($report.already_ok) link(s) already in place, nothing to add."
  }
  foreach ($c in @($report.conflicts)) { Write-Host "  Left alone: $c" -ForegroundColor Yellow }
  foreach ($e in @($report.errors)) { Write-Host "  Could not link: $e" -ForegroundColor Yellow }
} }

# ---- Start at login ---------------------------------------------------------

if ($Service) {
  # Run without a console window and append errors to the log. conhost's headless
  # mode gives the program a console nobody sees; older Windows uses a hidden PowerShell.
  $conhost = Join-Path $env:SystemRoot "System32\conhost.exe"
  $homePart = if ($DataDir) { "--home `"$homeDir`" " } else { "" }
  if (Test-Path $conhost) {
    $execute = $conhost
    # `call` first, so the line does not start with a quote: conhost rebuilds the
    # command line and a quoted-whole cmd command does not survive that.
    $arguments = "--headless cmd.exe /D /C call `"$bin`" ${homePart}serve 2>> `"$log`""
  } else {
    $execute = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $homePs = if ($DataDir) { "--home '$homeDir' " } else { "" }
    $arguments = "-NoProfile -WindowStyle Hidden -Command `"& '$bin' ${homePs}serve 2>> '$log'`""
  }
  $user = [Security.Principal.WindowsIdentity]::GetCurrent().Name

  Invoke-Step $TaskName "Start Arqab at login: $execute $arguments" {
    New-Item -ItemType Directory -Force -Path $homeDir | Out-Null
    $registered = $false
    try {
      $action = New-ScheduledTaskAction -Execute $execute -Argument $arguments
      $trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
      $principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
      $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
        -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
      Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $trigger -Principal $principal `
        -Settings $settings -Force -ErrorAction Stop | Out-Null
      $registered = $true
    } catch {
      Write-Host "Windows refused the scheduled task without an admin shell ($($_.Exception.Message.Trim()))."
    }
    if ($registered) {
      # An older install may have left the fallback entry; one start is enough.
      Remove-ItemProperty -Path $RunKey -Name $TaskName -ErrorAction SilentlyContinue
      Start-ScheduledTask -TaskName $TaskName
      Write-Host "Arqab now starts when you log in (scheduled task `"$TaskName`"; log: $log)."
    } else {
      # The per-user Run entry never needs admin.
      $command = "`"$execute`" $arguments"
      if ($command.Length -gt 259) { Stop-Install "The start command is too long for a Run entry ($($command.Length) characters). Use a shorter -DataDir." }
      if (-not (Test-Path $RunKey)) { New-Item -Path $RunKey -Force | Out-Null }
      Set-ItemProperty -Path $RunKey -Name $TaskName -Value $command -Type String
      Start-Process -FilePath $execute -ArgumentList $arguments -WindowStyle Hidden
      Write-Host "Arqab now starts when you log in (Run entry `"$TaskName`" for your account; log: $log)."
    }
  }
} elseif ($task) {
  # It was stopped for the build; put it back.
  Invoke-Step $TaskName "Start the scheduled task again" { Start-ScheduledTask -TaskName $TaskName }
}

Invoke-Step "arqab info" "Show where things are" {
  & $bin @homeArgs info
  Assert-ExitCode "arqab info"
}
if ($DataDir) { Write-Host "`nOpen a new PowerShell window so the arqab command is on your PATH." }
Write-Host "`nStart it now with: arqab   (then open the link that 'arqab info --show-key' prints)"
