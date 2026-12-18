# Installs a downloaded Pi Pocket Desktop setup over the installed app, then starts the app again (UPD). The app
# (crates/pp-desktop/src/updater/apply_windows.rs) embeds this file, writes it into its update cache folder, starts it
# with Windows PowerShell and no window, and quits. scripts/package-windows.ps1 runs the same file on the CI runner.
# The values come in environment variables, so a path with spaces needs no quoting:
#   PPD_UPDATE_SETUP     the verified pi-pocket-desktop-windows-x64-setup.exe
#   PPD_UPDATE_SHA256    its SHA-256 (lower-case hex), from the check before the start
#   PPD_UPDATE_VERSION   the version that it installs
#   PPD_UPDATE_DIR       the install folder (it has unins000.exe and unins000.dat)
#   PPD_UPDATE_WAIT_PID  the process id of the app that quits (0: none)
#   PPD_UPDATE_LOG       Setup's log file
#   PPD_UPDATE_RESULT    the result file that the app reads at its next start
# The result file has lines key=value: exit (0 success; 1 to 8 Inno Setup's exit codes; -1 Setup did not start;
# -2 the file changed after its check), version, setup, log. The app starts again on success and on failure.
$ErrorActionPreference = "Continue"

$setup = $env:PPD_UPDATE_SETUP
$expected = "$env:PPD_UPDATE_SHA256".ToLowerInvariant()
$dir = $env:PPD_UPDATE_DIR
$log = $env:PPD_UPDATE_LOG
$result = $env:PPD_UPDATE_RESULT
$waitPid = 0
[void][int]::TryParse("$env:PPD_UPDATE_WAIT_PID", [ref]$waitPid)

if (-not $setup -or -not $expected -or -not $dir -or -not $log -or -not $result) {
    exit 2
}

if ($waitPid -gt 0) {
    $app = Get-Process -Id $waitPid -ErrorAction SilentlyContinue
    if ($app) {
        $app | Wait-Process -Timeout 60 -ErrorAction SilentlyContinue
        if (-not $app.HasExited) {
            Stop-Process -Id $waitPid -Force -ErrorAction SilentlyContinue
            Start-Sleep -Seconds 1
        }
    }
}

$code = -1
$stream = $null
try {
    # The file stays open, readable for others but not writable, from its check until Setup ends: nobody can swap it.
    $stream = [System.IO.File]::Open($setup, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::Read)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $actual = ([BitConverter]::ToString($sha.ComputeHash($stream)) -replace '-', '').ToLowerInvariant()
    if ($actual -ne $expected) {
        $code = -2
        Add-Content -LiteralPath $log -Value "update-helper: SHA-256 $actual of $setup is not the checked $expected" -ErrorAction SilentlyContinue
    } else {
        $run = Start-Process -FilePath $setup -Wait -PassThru -ArgumentList @(
            "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/DIR=`"$dir`"", "/LOG=`"$log`""
        )
        $code = $run.ExitCode
    }
} catch {
    Add-Content -LiteralPath $log -Value "update-helper: Setup did not run: $($_.Exception.Message)" -ErrorAction SilentlyContinue
} finally {
    if ($stream) { $stream.Dispose() }
}

Set-Content -LiteralPath $result -Encoding UTF8 -Value @(
    "exit=$code", "version=$env:PPD_UPDATE_VERSION", "setup=$setup", "log=$log"
)

$exe = Join-Path $dir "pi-pocket-desktop.exe"
if (Test-Path -LiteralPath $exe) {
    Start-Process -FilePath $exe -WorkingDirectory $env:USERPROFILE
}
exit 0
