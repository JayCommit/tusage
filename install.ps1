#Requires -Version 5.1
<#
.SYNOPSIS
    Install or update tusage on Windows and add it to the user PATH.
.EXAMPLE
    irm https://raw.githubusercontent.com/JayCommit/tusage/main/install.ps1 | iex
#>

$ErrorActionPreference = "Stop"

$BaseUrl    = "https://github.com/JayCommit/tusage/releases/latest/download"
$AssetName  = "tusage-windows-x86_64.exe"
$InstallDir = if ($env:TUSAGE_INSTALL_DIR) { $env:TUSAGE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\tusage" }
$TargetExe  = Join-Path $InstallDir "tusage.exe"

[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

Write-Host ""
Write-Host "  tusage installer (Windows)" -ForegroundColor Cyan

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$TmpExe  = "$TargetExe.tmp"
$TmpSums = "$TargetExe.sha256.tmp"

Write-Host "  Downloading latest release..." -ForegroundColor Cyan
try {
    Invoke-WebRequest -Uri "$BaseUrl/$AssetName" -OutFile $TmpExe -UseBasicParsing
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $TmpSums -UseBasicParsing
} catch {
    Remove-Item -Force -ErrorAction SilentlyContinue $TmpExe, $TmpSums
    throw
}

$ExpectedHash = $null
foreach ($Line in (Get-Content -Path $TmpSums)) {
    if ($Line -match '^\s*([0-9a-fA-F]{64})\s+\*?tusage-windows-x86_64\.exe\s*$') {
        $ExpectedHash = $Matches[1].ToUpperInvariant()
        break
    }
}
Remove-Item -Force -ErrorAction SilentlyContinue $TmpSums

if (-not $ExpectedHash) {
    Remove-Item -Force -ErrorAction SilentlyContinue $TmpExe
    throw "Could not find SHA-256 checksum for '$AssetName' in SHA256SUMS.txt."
}

$ActualHash = (Get-FileHash -Path $TmpExe -Algorithm SHA256).Hash.ToUpperInvariant()
if ($ActualHash -ne $ExpectedHash) {
    Remove-Item -Force -ErrorAction SilentlyContinue $TmpExe
    throw "SHA-256 checksum mismatch for $AssetName! Expected: $ExpectedHash, Actual: $ActualHash"
}
Write-Host "  Verified SHA-256 checksum." -ForegroundColor Green

try {
    Move-Item -Force -Path $TmpExe -Destination $TargetExe
} catch {
    Remove-Item -Force -ErrorAction SilentlyContinue $TmpExe
    throw "Could not replace '$TargetExe'. If tusage.exe is currently running, close it and re-run the installer. Details: $($_.Exception.Message)"
}

# Persist InstallDir on User PATH (idempotent, no admin required)
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not $UserPath) { $UserPath = "" }
$PathParts = @($UserPath.Split(";") | Where-Object { $_ -and $_.Trim() -ne "" })
$AlreadyInPath = $PathParts | Where-Object { $_.TrimEnd("\") -ieq $InstallDir.TrimEnd("\") }

if (-not $AlreadyInPath) {
    $NewUserPath = ($PathParts + $InstallDir) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $NewUserPath, "User")
    Write-Host "  Added $InstallDir to your User PATH." -ForegroundColor Green
}

# Also update the current session PATH so `tusage` works right away
if (-not (($env:Path.Split(";")) | Where-Object { $_.TrimEnd("\") -ieq $InstallDir.TrimEnd("\") })) {
    $env:Path = "$InstallDir;$env:Path"
}

Write-Host ""
Write-Host "  Installed tusage -> $TargetExe" -ForegroundColor Green
Write-Host "  Run 'tusage' right now (or open any new terminal)!" -ForegroundColor White
Write-Host ""
