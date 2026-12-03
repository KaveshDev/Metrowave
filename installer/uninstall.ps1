$ErrorActionPreference = "SilentlyContinue"

$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Metrowave"
$StartShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Metrowave.lnk"
$DesktopShortcut = Join-Path ([Environment]::GetFolderPath("Desktop")) "Metrowave.lnk"
$RegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Metrowave"

Get-Process -Name "metrowave" -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

if (Test-Path $StartShortcut) { Remove-Item -Force $StartShortcut }
if (Test-Path $DesktopShortcut) { Remove-Item -Force $DesktopShortcut }
if (Test-Path $RegPath) { Remove-Item -Recurse -Force $RegPath }
if (Test-Path $InstallDir) { Remove-Item -Recurse -Force $InstallDir }

Write-Host "Metrowave has been uninstalled."
