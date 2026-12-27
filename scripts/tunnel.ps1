<#
.SYNOPSIS
  Puts Arqab on your own domain through a Cloudflare Tunnel that runs as a Windows service.

.DESCRIPTION
  Without -Apply this only prints what it would do and changes nothing.
  With -Apply it must run in PowerShell "Run as administrator".

  Before you run it: the domain's DNS is on Cloudflare and cloudflared is
  installed (docs/deploy.md, sections 2 and 3).

.EXAMPLE
  .\scripts\tunnel.ps1 -Hostname arqab.example.com
  .\scripts\tunnel.ps1 -Hostname arqab.example.com -Apply
  .\scripts\tunnel.ps1 -Hostname arqab.example.com -Remove -Apply
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][ValidatePattern('^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$')][string]$Hostname,
    [ValidatePattern('^[A-Za-z0-9][A-Za-z0-9_-]{0,62}$')][string]$TunnelName = 'arqab',
    [ValidateRange(1, 65535)][int]$Port = 7777,
    [string]$Cloudflared = 'cloudflared',
    [switch]$Remove,
    [switch]$Apply
)

$ErrorActionPreference = 'Stop'
$ServiceDir = Join-Path $env:SystemRoot 'System32\config\systemprofile\.cloudflared'
$UserDir = Join-Path $env:USERPROFILE '.cloudflared'
$ServiceKey = 'HKLM:\SYSTEM\CurrentControlSet\Services\Cloudflared'
$script:n = 0

function Step([string]$What, [scriptblock]$Do, [string]$Shows) {
    $script:n++
    Write-Host ("{0}. {1}" -f $script:n, $What)
    if ($Shows) { Write-Host "     $Shows" -ForegroundColor DarkGray }
    if ($Apply) { & $Do }
}

function Run([string[]]$CfArgs) {
    & $script:Exe @CfArgs
    if ($LASTEXITCODE -ne 0) { throw "cloudflared $($CfArgs -join ' ') failed with exit code $LASTEXITCODE" }
}

function TunnelId {
    $json = & $script:Exe tunnel list --output json --name $TunnelName 2>$null
    if ($LASTEXITCODE -ne 0 -or -not $json) { return $null }
    $found = @($json | ConvertFrom-Json) | Where-Object { $_.name -eq $TunnelName } | Select-Object -First 1
    if ($found) { return $found.id }
    return $null
}

if (-not $Apply) {
    Write-Host "Dry run: nothing is changed. Add -Apply (as administrator) to do it.`n" -ForegroundColor Yellow
}

# ----- cloudflared must be present and signed -----
$cmd = Get-Command $Cloudflared -ErrorAction SilentlyContinue
if (-not $cmd) {
    $msg = "cloudflared is not installed or not on PATH. See docs/deploy.md, section 3."
    if ($Apply) { throw $msg }
    Write-Host "Note: $msg`n" -ForegroundColor Yellow
    $script:Exe = $Cloudflared
} else {
    $script:Exe = $cmd.Source
    $sig = Get-AuthenticodeSignature $script:Exe
    $signer = if ($sig.SignerCertificate) { $sig.SignerCertificate.Subject } else { '(none)' }
    Write-Host "cloudflared: $($script:Exe)"
    Write-Host "  signature: $($sig.Status), signer: $signer`n"
    if ($sig.Status -ne 'Valid' -or $signer -notmatch 'Cloudflare') {
        $msg = "The cloudflared signature is not a valid Cloudflare signature. Do not run it; download it again from Cloudflare's release page."
        if ($Apply) { throw $msg }
        Write-Host "Note: $msg`n" -ForegroundColor Red
    }
}

if ($Apply) {
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $admin) { throw "With -Apply, run this from PowerShell opened with 'Run as administrator'." }
}

# ----- remove -----
if ($Remove) {
    Step "Stop and remove the Cloudflared service" {
        if (Get-Service cloudflared -ErrorAction SilentlyContinue) {
            Stop-Service cloudflared -ErrorAction SilentlyContinue
            Run @('service', 'uninstall')
        }
    } "cloudflared service uninstall"
    Step "Delete the tunnel '$TunnelName' at Cloudflare" {
        if (TunnelId) { Run @('tunnel', 'delete', $TunnelName) }
    } "cloudflared tunnel delete $TunnelName"
    Step "Delete the service's copy of the config and credentials" {
        if (Test-Path $ServiceDir) { Remove-Item -Recurse -Force -Confirm:$false $ServiceDir }
    } "Remove-Item $ServiceDir"
    Write-Host "`nStill yours to do: delete the CNAME record for $Hostname in the Cloudflare dashboard (DNS, Records)."
    if (-not $Apply) { Write-Host "`nDry run finished. Nothing was changed." -ForegroundColor Yellow }
    return
}

# ----- create -----
Step "Sign cloudflared in to your Cloudflare account (a browser opens; pick the domain)" {
    if (-not (Test-Path (Join-Path $UserDir 'cert.pem'))) { Run @('tunnel', 'login') }
} "cloudflared tunnel login        (skipped when $UserDir\cert.pem exists)"

Step "Create the named tunnel '$TunnelName'" {
    if (-not (TunnelId)) { Run @('tunnel', 'create', $TunnelName) }
} "cloudflared tunnel create $TunnelName        (skipped when it exists)"

Step "Point $Hostname at the tunnel (adds a proxied CNAME in your Cloudflare zone)" {
    Run @('tunnel', 'route', 'dns', $TunnelName, $Hostname)
} "cloudflared tunnel route dns $TunnelName $Hostname"

$id = if ($Apply) { TunnelId } else { '<tunnel-id>' }
if ($Apply -and -not $id) { throw "Could not find the tunnel '$TunnelName' after creating it." }
$config = @"
tunnel: $id
credentials-file: $ServiceDir\$id.json
ingress:
  - hostname: $Hostname
    service: http://127.0.0.1:$Port
  - service: http_status:404
"@

Step "Write the service's config and copy the tunnel credentials next to it" {
    $cred = Join-Path $UserDir "$id.json"
    if (-not (Test-Path $cred)) { throw "Missing $cred. If the tunnel was created on another computer, delete it there and run this again." }
    New-Item -ItemType Directory -Force $ServiceDir | Out-Null
    Copy-Item $cred (Join-Path $ServiceDir "$id.json") -Force
    Set-Content -Path (Join-Path $ServiceDir 'config.yml') -Value $config -Encoding ascii
    Run @('--config', (Join-Path $ServiceDir 'config.yml'), 'tunnel', 'ingress', 'validate')
} "$ServiceDir\config.yml:`n$(($config -split "`n" | ForEach-Object { "       $_" }) -join "`n")"

Step "Install the Cloudflared Windows service and make it use that config" {
    if (-not (Get-Service cloudflared -ErrorAction SilentlyContinue)) { Run @('service', 'install') }
    $image = '"{0}" --config="{1}" tunnel run' -f $script:Exe, (Join-Path $ServiceDir 'config.yml')
    Set-ItemProperty -Path $ServiceKey -Name ImagePath -Value $image
    Set-Service cloudflared -StartupType Automatic
} "cloudflared service install; ImagePath = `"<cloudflared>`" --config=`"$ServiceDir\config.yml`" tunnel run"

Step "Start the service" {
    Restart-Service cloudflared
    Start-Sleep -Seconds 3
    Get-Service cloudflared | Format-Table Name, Status, StartType -AutoSize | Out-String | Write-Host
} "Restart-Service cloudflared"

Write-Host ""
if ($Apply) {
    Write-Host "Done. Now set  public_origin = `"https://$Hostname`"  in Arqab's config.toml, restart Arqab,"
    Write-Host "run 'arqab info --show-key', and create a passkey on each device (docs/deploy.md, section 5)."
} else {
    Write-Host "Dry run finished. Nothing was changed." -ForegroundColor Yellow
}
