# Finds, and stops, a running Pi Pocket Desktop of one install. Setup and the uninstaller run it (installer.iss) with
# Windows PowerShell, and write what it prints to their logs. The pattern is the one of Pi Pocket's own
# packaging/windows/stop-pi-pocket.ps1.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File stop-app.ps1 -App <install folder> [-Check]
#
# Processes are found by their executable path: the app (pi-pocket-desktop.exe of this install), and the install's
# node.exe with what it started (the local Pi Pocket server and its agents). Never a process of another install, of
# Pi Pocket itself, or of a tunnel in %USERPROFILE%\.pi-pocket (Pi Pocket can share it).
#
# -Check: exit 1 when the app or its server runs, 0 when not. Otherwise it asks the app window to close, waits up to
# 20 seconds (the app stops its server itself), then ends what is left, again until none is left.
param(
    [Parameter(Mandatory = $true)][string]$App,
    [switch]$Check
)

$ErrorActionPreference = "Continue"
$appExe = Join-Path $App "pi-pocket-desktop.exe"
$nodeDir = (Join-Path $App "node") + "\"

function Test-Under([string]$Path, [string]$Folder) {
    return $Path -and $Path.StartsWith($Folder, [StringComparison]::OrdinalIgnoreCase)
}

function Find-App {
    $all = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
    $desktop = @($all | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.Equals($appExe, [StringComparison]::OrdinalIgnoreCase) })
    $rest = @($all | Where-Object { Test-Under $_.ExecutablePath $nodeDir })

    return @{ Desktop = $desktop; Rest = $rest }
}

function Show([string]$What, $Found) {
    foreach ($each in $Found.Desktop + $Found.Rest) {
        Write-Output "$What $($each.ProcessId) $($each.Name)"
    }
}

$found = Find-App
Show "Runs:" $found

if ($Check) {
    if ($found.Desktop.Count + $found.Rest.Count -gt 0) { exit 1 } else { exit 0 }
}

if ($found.Desktop.Count -gt 0) {
    foreach ($each in $found.Desktop) {
        $process = Get-Process -Id $each.ProcessId -ErrorAction SilentlyContinue
        if ($process) { [void]$process.CloseMainWindow() }
    }
    for ($wait = 0; $wait -lt 20 -and (Find-App).Desktop.Count -gt 0; $wait++) {
        Start-Sleep -Seconds 1
    }
}

for ($round = 0; $round -lt 5; $round++) {
    $found = Find-App

    if ($found.Desktop.Count + $found.Rest.Count -eq 0) {
        Write-Output "Pi Pocket Desktop is stopped."
        exit 0
    }

    Show "Stopping:" $found

    foreach ($each in $found.Desktop + $found.Rest) {
        & taskkill.exe /F /T /PID $each.ProcessId 2>&1 | Out-Null
    }

    Start-Sleep -Seconds 1
}

Show "Still runs:" (Find-App)
exit 1
