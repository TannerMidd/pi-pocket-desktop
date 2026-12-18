# Closes Pi Pocket Desktop and the processes that run from its install folder (the app, the bundled
# node.exe of its local server and of the agents under it). The installer runs it before an upgrade,
# the uninstaller before it removes files. Windows PowerShell 5.1 runs it.
#   -Check: exit code 1 when a process runs from the folder, else 0. Nothing stops.
#   else:   ask the app window to close, wait up to 15 s, then stop each process that still runs
#           from the folder. Exit code 0 when none runs at the end, else 1.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)] [string] $AppDir,
    [switch] $Check
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$prefix = $AppDir.TrimEnd('\') + '\'

function Get-AppProcess {
    Get-Process -ErrorAction SilentlyContinue | Where-Object {
        $path = $null
        try { $path = $_.Path } catch { $path = $null }
        $path -and $path.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)
    }
}

if ($Check) {
    if (@(Get-AppProcess).Count -gt 0) { exit 1 }
    exit 0
}

# The app stops its server itself when its window closes.
$apps = @(Get-AppProcess | Where-Object { $_.ProcessName -eq 'pi-pocket-desktop' })
foreach ($app in $apps) {
    try { [void]$app.CloseMainWindow() } catch { Write-Verbose "CloseMainWindow: $_" }
}
$deadline = (Get-Date).AddSeconds(15)
while ($apps.Count -gt 0 -and (Get-Date) -lt $deadline -and @(Get-AppProcess).Count -gt 0) {
    Start-Sleep -Milliseconds 300
}

foreach ($process in @(Get-AppProcess)) {
    try { Stop-Process -Id $process.Id -Force -ErrorAction Stop } catch { Write-Verbose "Stop-Process: $_" }
}
Start-Sleep -Milliseconds 500
if (@(Get-AppProcess).Count -gt 0) { exit 1 }
exit 0
