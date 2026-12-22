<#
.SYNOPSIS
    Installs ambimonitor-rs for you and starts it each time you sign in to Windows, or undoes that.

.DESCRIPTION
    Copies target\release\ambimonitor-rs.exe and ambimonitor-rs-settings.exe to
    %LOCALAPPDATA%\Programs\ambimonitor-rs, so that rebuilding the project does not collide with the
    running program, adds "Ambimonitor Settings" to the Start menu, has Windows start the program
    when you sign in, and starts it at once. This needs no administrator rights. Run it again after
    rebuilding to update the copies.

    SyncLight would keep changing the same strip. So the script also switches off that SyncLight
    starts when you sign in, as the Task Manager does it. It does not stop a SyncLight that runs, and
    it does not uninstall it.

    -Uninstall stops the program and removes all of this. If the script had switched off SyncLight's
    start, it switches it on again. The settings stay, in %APPDATA%\ambimonitor-rs.

.EXAMPLE
    pwsh -File scripts\autostart.ps1
#>
param([switch]$Uninstall)

$ErrorActionPreference = "Stop"
$Name = "ambimonitor-rs"
$Files = "ambimonitor-rs.exe", "ambimonitor-rs-settings.exe"
$Dir = Join-Path $env:LOCALAPPDATA "Programs\$Name"
$Exe = Join-Path $Dir $Files[0]
$Window = Join-Path $Dir $Files[1]
$Shortcut = Join-Path ([Environment]::GetFolderPath("Programs")) "Ambimonitor Settings.lnk"
# What Windows starts at sign-in, and what of that is switched off in the Task Manager.
$Run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$Approved = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
$SyncLight = "electron.app.SyncLight"
# Left in $Dir when this script switched off SyncLight's start, so that -Uninstall switches it on again.
$Marker = Join-Path $Dir "synclight-start-disabled"

function Get-Value([string]$Key, [string]$Value) {
    (Get-ItemProperty -Path $Key -Name $Value -ErrorAction SilentlyContinue).$Value
}

function Set-SyncLightStart([bool]$Enabled) {
    # The first number says whether it is on, and the last eight since when it is off.
    $data = if ($Enabled) { [byte[]](2, 0, 0, 0) + [byte[]]::new(8) }
    else { [byte[]](3, 0, 0, 0) + [BitConverter]::GetBytes([DateTime]::Now.ToFileTime()) }
    if (-not (Test-Path $Approved)) { New-Item -Path $Approved -Force | Out-Null }
    Set-ItemProperty -Path $Approved -Name $SyncLight -Value ([byte[]]$data) -Type Binary
}

# Only one copy of each program can run, wherever it was started. Stop them, so that they can be replaced or removed.
Get-Process -Name $Name -ErrorAction SilentlyContinue | ForEach-Object {
    # This switches the strip off first.
    Start-Process -FilePath $_.Path -ArgumentList "--stop" -Wait
    if (-not $_.WaitForExit(1000)) { $_.Kill(); $_.WaitForExit(5000) | Out-Null }
}
Get-Process -Name "$Name-settings" -ErrorAction SilentlyContinue | ForEach-Object {
    $_.CloseMainWindow() | Out-Null
    if (-not $_.WaitForExit(5000)) { $_.Kill(); $_.WaitForExit(5000) | Out-Null }
}

if ($Uninstall) {
    foreach ($key in $Run, $Approved) { Remove-ItemProperty -Path $key -Name $Name -ErrorAction SilentlyContinue }
    if ((Test-Path $Marker) -and (Get-Value $Run $SyncLight)) {
        Set-SyncLightStart $true
        Write-Host "SyncLight starts when you sign in again."
    }
    if (Test-Path $Shortcut) { Remove-Item -Force $Shortcut }
    if (Test-Path $Dir) { Remove-Item -Recurse -Force $Dir }
    Write-Host "Removed ambimonitor-rs."
    $settings = Join-Path $env:APPDATA $Name
    if (Test-Path $settings) { Write-Host "Your settings are still in $settings." }
    return
}

$build = Join-Path $PSScriptRoot "..\target\release"
foreach ($file in $Files) {
    if (-not (Test-Path (Join-Path $build $file))) {
        throw "$(Join-Path $build $file) not found; build it first with: cargo build --release"
    }
}
New-Item -ItemType Directory -Force -Path $Dir | Out-Null
foreach ($file in $Files) {
    # A stopped program can hold its file for a moment.
    for ($try = 1; ; $try++) {
        try {
            Copy-Item -Path (Join-Path $build $file) -Destination (Join-Path $Dir $file) -Force
            break
        } catch {
            if ($try -ge 10) { throw }
            Start-Sleep -Milliseconds 500
        }
    }
}
Write-Host "Copied both programs to $Dir."

$link = (New-Object -ComObject WScript.Shell).CreateShortcut($Shortcut)
$link.TargetPath = $Window
$link.WorkingDirectory = $Dir
$link.Description = "Colors, screen sync and effects for the LED strip around the monitor"
$link.Save()
Write-Host "Added 'Ambimonitor Settings' to the Start menu."

Set-ItemProperty -Path $Run -Name $Name -Value "`"$Exe`"" -Type String
Remove-ItemProperty -Path $Approved -Name $Name -ErrorAction SilentlyContinue
Write-Host "The program starts when you sign in."

if (Get-Value $Run $SyncLight) {
    $approval = Get-Value $Approved $SyncLight
    # An odd number means that it is switched off already.
    if (-not $approval -or $approval[0] % 2 -eq 0) {
        Set-SyncLightStart $false
        New-Item -ItemType File -Force -Path $Marker | Out-Null
        Write-Host "SyncLight does not start when you sign in any more."
    }
}
if (Get-Process -Name "SyncLight" -ErrorAction SilentlyContinue) {
    Write-Warning "SyncLight is running, and both would change the strip. Quit it with its icon next to the clock."
}

Start-Process -FilePath $Exe -WorkingDirectory $Dir
Write-Host "Started it. Its log: $(Join-Path $Dir "$Name.log")"
