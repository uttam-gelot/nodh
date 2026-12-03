# Installs nodh for the current user on Windows. No administrator rights needed.
#
# Puts nodh.exe in %LOCALAPPDATA%\Programs\nodh\bin and adds that folder to the
# user PATH (HKCU\Environment). Run it again to upgrade.
#
# Usage:
#   irm https://github.com/uttam-gelot/nodh/releases/latest/download/install.ps1 | iex
#   .\install.ps1 -Version 0.4.0
#   .\install.ps1 -Zip .\nodh-x86_64-pc-windows-msvc.zip
[CmdletBinding()]
param(
    # A release tag without the leading "v". Empty means the latest release.
    [string]$Version = "",
    # A local release .zip to install instead of a download.
    [string]$Zip = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Repo = "uttam-gelot/nodh"
$BinDir = Join-Path $env:LOCALAPPDATA "Programs\nodh\bin"

function Get-Target {
    switch ($env:PROCESSOR_ARCHITECTURE) {
        "AMD64" { return "x86_64-pc-windows-msvc" }
        "ARM64" { return "aarch64-pc-windows-msvc" }
        default { throw "nodh has no build for $($env:PROCESSOR_ARCHITECTURE)." }
    }
}

function Get-Archive {
    if ($Zip -ne "") {
        return (Resolve-Path $Zip).Path
    }
    $name = "nodh-$(Get-Target).zip"
    if ($Version -eq "") {
        $url = "https://github.com/$Repo/releases/latest/download/$name"
    } else {
        $url = "https://github.com/$Repo/releases/download/v$Version/$name"
    }
    $dest = Join-Path ([System.IO.Path]::GetTempPath()) $name
    Write-Host "Downloading $url"
    Invoke-WebRequest -Uri $url -OutFile $dest -UseBasicParsing
    return $dest
}

function Add-ToUserPath([string]$dir) {
    $current = [Environment]::GetEnvironmentVariable("Path", "User")
    $parts = @()
    if ($current) {
        $parts = $current.Split(";") | Where-Object { $_ -ne "" }
    }
    if ($parts -contains $dir) {
        return $false
    }
    [Environment]::SetEnvironmentVariable("Path", (($parts + $dir) -join ";"), "User")
    return $true
}

$archive = Get-Archive
$staging = Join-Path ([System.IO.Path]::GetTempPath()) ("nodh-install-" + [guid]::NewGuid())
Expand-Archive -Path $archive -DestinationPath $staging
try {
    $exe = Get-ChildItem -Path $staging -Recurse -Filter "nodh.exe" | Select-Object -First 1
    if ($null -eq $exe) {
        throw "The archive holds no nodh.exe."
    }
    New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
    Copy-Item -Force $exe.FullName (Join-Path $BinDir "nodh.exe")
} finally {
    Remove-Item -Recurse -Force $staging
}

$added = Add-ToUserPath $BinDir
Write-Host "Installed nodh to $BinDir"
if ($added) {
    Write-Host "Added $BinDir to your PATH. Open a new terminal to use nodh."
}
