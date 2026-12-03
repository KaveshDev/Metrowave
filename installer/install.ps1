param(
    [switch]$DesktopShortcut,
    [switch]$NoLaunch
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir
$ExeCandidates = @(
    (Join-Path $ScriptDir "metrowave.exe"),
    (Join-Path $RepoRoot "target\release\metrowave.exe")
)
$SourceExe = $ExeCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $SourceExe) {
    throw "Could not find metrowave.exe next to the installer or in target\release\metrowave.exe."
}

$IconCandidates = @(
    (Join-Path $ScriptDir "metrowave.ico"),
    (Join-Path $RepoRoot "assets\metrowave.ico")
)
$SourceIco = $IconCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1

$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Metrowave"
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

$DestExe = Join-Path $InstallDir "metrowave.exe"
Copy-Item -Path $SourceExe -Destination $DestExe -Force

$DestIco = Join-Path $InstallDir "metrowave.ico"
if ($SourceIco) {
    Copy-Item -Path $SourceIco -Destination $DestIco -Force
}

$UninstallScript = Join-Path $InstallDir "uninstall.ps1"
$LocalUninstall = Join-Path $ScriptDir "uninstall.ps1"
if (Test-Path $LocalUninstall) {
    Copy-Item -Path $LocalUninstall -Destination $UninstallScript -Force
}

$WshShell = New-Object -ComObject WScript.Shell

# Start Menu shortcut (allows Windows Search to index and launch Metrowave)
$StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
New-Item -ItemType Directory -Path $StartMenuDir -Force | Out-Null
$StartShortcut = $WshShell.CreateShortcut((Join-Path $StartMenuDir "Metrowave.lnk"))
$StartShortcut.TargetPath = $DestExe
$StartShortcut.WorkingDirectory = $InstallDir
if (Test-Path $DestIco) {
    $StartShortcut.IconLocation = $DestIco
}
$StartShortcut.Description = "Metrowave - YouTube Music Desktop Client"
$StartShortcut.Save()

if ($DesktopShortcut) {
    $DesktopDir = [Environment]::GetFolderPath("Desktop")
    $DeskShortcut = $WshShell.CreateShortcut((Join-Path $DesktopDir "Metrowave.lnk"))
    $DeskShortcut.TargetPath = $DestExe
    $DeskShortcut.WorkingDirectory = $InstallDir
    if (Test-Path $DestIco) {
        $DeskShortcut.IconLocation = $DestIco
    }
    $DeskShortcut.Description = "Metrowave - YouTube Music Desktop Client"
    $DeskShortcut.Save()
}

# Register in Windows Apps & Features (HKCU, no admin required)
$RegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Metrowave"
New-Item -Path $RegPath -Force | Out-Null
Set-ItemProperty -Path $RegPath -Name "DisplayName" -Value "Metrowave"
Set-ItemProperty -Path $RegPath -Name "DisplayVersion" -Value "0.1.0"
Set-ItemProperty -Path $RegPath -Name "Publisher" -Value "Kavesh"
Set-ItemProperty -Path $RegPath -Name "InstallLocation" -Value $InstallDir
if (Test-Path $DestIco) {
    Set-ItemProperty -Path $RegPath -Name "DisplayIcon" -Value $DestIco
}
Set-ItemProperty -Path $RegPath -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$UninstallScript`""
Set-ItemProperty -Path $RegPath -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $RegPath -Name "NoRepair" -Value 1 -Type DWord

Write-Host "Metrowave installed to $InstallDir"
Write-Host "Start Menu shortcut created so Windows Search can find Metrowave."

if (-not $NoLaunch) {
    Start-Process -FilePath $DestExe
}
