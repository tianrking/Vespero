param(
    [string]$EnvFile = ""
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($EnvFile)) {
    $EnvFile = Join-Path $Root "vespero.env"
}

function Set-EnvFromFile {
    param([string]$Path)
    if (!(Test-Path $Path)) {
        return
    }

    Get-Content $Path | ForEach-Object {
        $Line = $_.Trim()
        if ([string]::IsNullOrWhiteSpace($Line) -or $Line.StartsWith("#")) {
            return
        }
        $Parts = $Line.Split("=", 2)
        if ($Parts.Count -ne 2) {
            return
        }
        [Environment]::SetEnvironmentVariable($Parts[0].Trim(), $Parts[1].Trim(), "Process")
    }
}

function Set-DefaultEnv {
    param([string]$Name, [string]$Value)
    if ([string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($Name, "Process"))) {
        [Environment]::SetEnvironmentVariable($Name, $Value, "Process")
    }
}

function Convert-ToAbsolutePath {
    param([string]$Value)
    if ([string]::IsNullOrWhiteSpace($Value)) {
        return $Value
    }
    if ([System.IO.Path]::IsPathRooted($Value)) {
        return $Value
    }
    return [System.IO.Path]::GetFullPath((Join-Path $Root $Value))
}

Set-EnvFromFile $EnvFile

Set-DefaultEnv "VESPERO_CONTROL" "127.0.0.1:18081"
Set-DefaultEnv "VESPERO_RELAY" "127.0.0.1:19080"
Set-DefaultEnv "VESPERO_DATA_DIR" (Join-Path $Root "data")
Set-DefaultEnv "VESPERO_WEB_DIR" (Join-Path $Root "web")
Set-DefaultEnv "VESPERO_TUN" "vespero0"
Set-DefaultEnv "VESPERO_REFRESH_SECONDS" "1260"
Set-DefaultEnv "VESPERO_MAX_NODES" "300"
Set-DefaultEnv "VESPERO_VPNGATE_CATALOG_URL" "https://www.vpngate.net/api/iphone/"
Set-DefaultEnv "VESPERO_OPENVPN_CMD" "openvpn.exe"
Set-DefaultEnv "VESPERO_OPENVPN_AUTH_USER" "vpn"
Set-DefaultEnv "VESPERO_OPENVPN_AUTH_PASS" "vpn"
Set-DefaultEnv "VESPERO_TOR_CMD" "tor.exe"
Set-DefaultEnv "VESPERO_TOR_SOCKS" "127.0.0.1:19050"

$DataDir = Convert-ToAbsolutePath $env:VESPERO_DATA_DIR
$WebDir = Convert-ToAbsolutePath $env:VESPERO_WEB_DIR
[Environment]::SetEnvironmentVariable("VESPERO_DATA_DIR", $DataDir, "Process")
[Environment]::SetEnvironmentVariable("VESPERO_WEB_DIR", $WebDir, "Process")
New-Item -ItemType Directory -Force -Path $DataDir | Out-Null

if ([string]::IsNullOrWhiteSpace($env:VESPERO_TOKEN) -or $env:VESPERO_TOKEN -eq "__GENERATE_ON_INSTALL__") {
    $Token = [Guid]::NewGuid().ToString("N") + [Guid]::NewGuid().ToString("N").Substring(0, 4)
    [Environment]::SetEnvironmentVariable("VESPERO_TOKEN", $Token, "Process")

    if (Test-Path $EnvFile) {
        $Lines = Get-Content $EnvFile
        $Found = $false
        $Updated = foreach ($Line in $Lines) {
            if ($Line -match "^VESPERO_TOKEN=") {
                $Found = $true
                "VESPERO_TOKEN=$Token"
            } else {
                $Line
            }
        }
        if (!$Found) {
            $Updated += "VESPERO_TOKEN=$Token"
        }
        Set-Content -Path $EnvFile -Value $Updated -Encoding ascii
    }
}

$Exe = Join-Path $Root "vespero.exe"
if (!(Test-Path $Exe)) {
    throw "Missing executable: $Exe"
}

Write-Host "Véspero for Windows"
Write-Host "Control UI: http://$env:VESPERO_CONTROL"
Write-Host "Relay:      socks5/http://$env:VESPERO_RELAY"
Write-Host "Token:      $env:VESPERO_TOKEN"
Write-Host ""
Write-Host "Windows note: VPNGate device binding is Linux-only; Direct and Tor work normally."
Write-Host "Use Linux for isolated VPNGate tunnel routing."
Write-Host ""

& $Exe
exit $LASTEXITCODE
