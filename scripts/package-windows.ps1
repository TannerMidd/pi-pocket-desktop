<#
.SYNOPSIS
Builds the per-user Windows installer of Pi Pocket Desktop from the staged release bundle, then
tests it: a silent install, `--version`, the Start menu shortcut, the uninstall entry, a silent
uninstall. Any wrong result fails the script (and the workflow job).

.EXAMPLE
./scripts/package-windows.ps1 -Bundle dist\pi-pocket-desktop-windows-x64 -Version 0.1.0-alpha.1 -Out dist\pi-pocket-desktop-windows-x64-setup.exe

.NOTES
It downloads Inno Setup 7.1.1 and checks its SHA-256 (the version and the value that Pi Pocket's own
packaging/windows/build.ps1 pins), so it does not depend on the runner image. -ChecksOnly runs only the
bundle and .exe checks (they also run on Linux or macOS PowerShell).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)] [string] $Bundle,
    [Parameter(Mandatory = $true)] [string] $Version,
    [Parameter(Mandatory = $true)] [string] $Out,
    [switch] $ChecksOnly
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$AppName = 'Pi Pocket Desktop'
$AppId = '{378FD136-120E-4E49-83FB-048EC60821AF}'
$ExeName = 'pi-pocket-desktop.exe'
$MaxPath = 259
# The SHA256 that https://github.com/jrsoftware/issrc/releases lists for the file (as Pi Pocket's build.ps1).
$InnoVersion = '7.1.1'
$InnoSha256 = '8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0'
$ProgressPreference = 'SilentlyContinue'

function Fail([string] $Message) {
    throw "package-windows: $Message"
}

# The subsystem, the imported DLL names, and the resource ids (type -> ids) of a PE32+ (x64) file.
function Get-PeInfo([string] $Path) {
    $b = [System.IO.File]::ReadAllBytes($Path)
    if ([BitConverter]::ToUInt16($b, 0) -ne 0x5A4D) { Fail "$Path is not a PE file (no MZ header)" }
    $pe = [BitConverter]::ToInt32($b, 0x3C)
    if ([BitConverter]::ToUInt32($b, $pe) -ne 0x4550) { Fail "$Path has no PE signature" }
    $coff = $pe + 4
    $sectionCount = [BitConverter]::ToUInt16($b, $coff + 2)
    $optionalSize = [BitConverter]::ToUInt16($b, $coff + 16)
    $optional = $coff + 20
    if ([BitConverter]::ToUInt16($b, $optional) -ne 0x20B) { Fail "$Path is not a PE32+ (x64) file" }
    $subsystem = [BitConverter]::ToUInt16($b, $optional + 68)
    $importRva = [BitConverter]::ToUInt32($b, $optional + 112 + 8)
    $sections = @()
    for ($i = 0; $i -lt $sectionCount; $i++) {
        $s = $optional + $optionalSize + 40 * $i
        $sections += [pscustomobject]@{
            VirtualSize = [BitConverter]::ToUInt32($b, $s + 8)
            VirtualAddress = [BitConverter]::ToUInt32($b, $s + 12)
            RawSize = [BitConverter]::ToUInt32($b, $s + 16)
            RawPointer = [BitConverter]::ToUInt32($b, $s + 20)
        }
    }
    $toOffset = {
        param([uint32] $Rva)
        foreach ($sec in $sections) {
            $size = [Math]::Max($sec.VirtualSize, $sec.RawSize)
            if ($Rva -ge $sec.VirtualAddress -and $Rva -lt $sec.VirtualAddress + $size) {
                return [int64]($Rva - $sec.VirtualAddress + $sec.RawPointer)
            }
        }
        Fail "RVA $Rva is in no section of $Path"
    }
    $imports = @()
    if ($importRva -ne 0) {
        $d = & $toOffset $importRva
        while ($true) {
            $nameRva = [BitConverter]::ToUInt32($b, $d + 12)
            if ($nameRva -eq 0) { break }
            $n = & $toOffset $nameRva
            $end = [Array]::IndexOf($b, [byte]0, [int]$n)
            $imports += [System.Text.Encoding]::ASCII.GetString($b, [int]$n, $end - [int]$n)
            $d += 20
        }
    }
    # The resource tree's first 2 levels: type (14 = icon group, 16 = version) and the ids under it.
    $resources = @{}
    $resourceRva = [BitConverter]::ToUInt32($b, $optional + 112 + 16)
    if ($resourceRva -ne 0) {
        $root = & $toOffset $resourceRva
        $readIds = {
            param([int64] $Dir)
            $count = [BitConverter]::ToUInt16($b, $Dir + 12) + [BitConverter]::ToUInt16($b, $Dir + 14)
            for ($i = 0; $i -lt $count; $i++) {
                $e = $Dir + 16 + 8 * $i
                [pscustomobject]@{ Id = [BitConverter]::ToUInt32($b, $e); Offset = [BitConverter]::ToUInt32($b, $e + 4) }
            }
        }
        foreach ($type in & $readIds $root) {
            if (($type.Id -band 0x80000000) -ne 0 -or ($type.Offset -band 0x80000000) -eq 0) { continue }
            $resources[[int]$type.Id] = @(& $readIds ($root + ($type.Offset -band 0x7FFFFFFF)) |
                Where-Object { ($_.Id -band 0x80000000) -eq 0 } | ForEach-Object { [int]$_.Id })
        }
    }
    [pscustomobject]@{ Subsystem = [int]$subsystem; Imports = $imports; Resources = $resources }
}

# 1. The bundle: the files that the app and the licences need.
$bundleDir = (Resolve-Path -LiteralPath $Bundle).Path.TrimEnd('\', '/')
$required = @(
    $ExeName,
    'node/node.exe',
    'node/LICENSE',
    'server/node_modules/pi-pocket/bin/pi-pocket.js',
    'server/node_modules/pi-pocket/package.json',
    'assets/pi-pocket-desktop.svg',
    'LICENSE',
    'THIRD-PARTY-NOTICES'
)
foreach ($rel in $required) {
    if (-not (Test-Path -LiteralPath (Join-Path $bundleDir $rel) -PathType Leaf)) { Fail "the bundle has no $rel" }
}

$v = $Version.Trim()
if ($v.StartsWith('v')) { $v = $v.Substring(1) }
if ($v -notmatch '^(\d+)\.(\d+)\.(\d+)(-[0-9A-Za-z.-]+)?$') { Fail "version '$Version' is not SemVer" }
$numericVersion = "$($Matches[1]).$($Matches[2]).$($Matches[3]).0"

# 2. The .exe: a GUI program (no console window) with the C runtime linked in (no VCRUNTIME140.dll).
$pe = Get-PeInfo (Join-Path $bundleDir $ExeName)
Write-Host "$ExeName subsystem: $($pe.Subsystem); imports: $($pe.Imports -join ', ')"
if ($pe.Subsystem -ne 2) { Fail "$ExeName is not a Windows GUI program (subsystem $($pe.Subsystem), want 2): it opens a console window" }
$runtimeDlls = @($pe.Imports | Where-Object { $_ -match '^(vcruntime|msvcp)\d+(_\d+)?\.dll$' })
if ($runtimeDlls.Count -gt 0) { Fail "$ExeName needs $($runtimeDlls -join ', '): build it with target-feature=+crt-static" }
# WIN-ICON: icon 1 (Explorer, the Start menu, the window and the taskbar through rune::set_app_icon_resource(1))
# and the version resource, which crates/pp-desktop/build.rs links in.
if (-not $pe.Resources.ContainsKey(14) -or $pe.Resources[14] -notcontains 1) { Fail "$ExeName has no icon resource 1 (build.rs did not link the .res)" }
if (-not $pe.Resources.ContainsKey(16)) { Fail "$ExeName has no version resource" }

# 3. The longest path in the bundle, against the Windows path limit (260).
$longest = Get-ChildItem -LiteralPath $bundleDir -Recurse -Force |
    ForEach-Object { $_.FullName.Substring($bundleDir.Length + 1) } |
    Sort-Object Length -Descending | Select-Object -First 1
$maxRel = $longest.Length
$defaultRoot = 'C:\Users\' + ('u' * 20) + '\AppData\Local\Programs\Pi Pocket Desktop'
Write-Host "Longest path in the bundle: $maxRel characters ($longest)"
Write-Host "Margin under the default folder for a 20-character user name: $($MaxPath - $defaultRoot.Length - 1 - $maxRel) characters"
if ($defaultRoot.Length + 1 + $maxRel -gt $MaxPath) { Fail "the bundle has a path that is too long for the default install folder" }

if ($ChecksOnly) {
    Write-Host 'Checks passed (-ChecksOnly: no installer built).'
    exit 0
}

# WIN-ICON: the version resource as Windows reads it (Explorer's Details, Task Manager's name).
$info = (Get-Item -LiteralPath (Join-Path $bundleDir $ExeName)).VersionInfo
Write-Host "$ExeName version resource: $($info.ProductName) $($info.ProductVersion) ($($info.FileDescription))"
if ($info.ProductName -ne 'Pi Pocket Desktop' -or $info.ProductVersion -ne $v) { Fail "$ExeName has the version resource '$($info.ProductName) $($info.ProductVersion)', want 'Pi Pocket Desktop $v'" }

# 4. Inno Setup, pinned.
# RUNNER_TEMP on GitHub: %TEMP% there is an 8.3 short path (RUNNER~1), and process paths are long ones.
$tempRoot = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
$work = Join-Path $tempRoot "ppd-installer-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $work | Out-Null
$innoSetup = Join-Path $work "innosetup-$InnoVersion-x64.exe"
$innoUrl = "https://github.com/jrsoftware/issrc/releases/download/is-$($InnoVersion.Replace('.', '_'))/innosetup-$InnoVersion-x64.exe"
Write-Host "Downloading $innoUrl"
Invoke-WebRequest -Uri $innoUrl -OutFile $innoSetup -UseBasicParsing
$actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $innoSetup).Hash.ToLowerInvariant()
if ($actual -ne $InnoSha256) { Fail "SHA256 of $innoUrl is $actual, not the pinned $InnoSha256" }
$innoDir = Join-Path $work 'inno'
$inno = Start-Process -FilePath $innoSetup -Wait -PassThru -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', '/CURRENTUSER', '/NOICONS', "/DIR=`"$innoDir`"")
if ($inno.ExitCode -ne 0) { Fail "Inno Setup's installer exited with $($inno.ExitCode)" }
$isccPath = Join-Path $innoDir 'ISCC.exe'
if (-not (Test-Path -LiteralPath $isccPath)) { Fail "no ISCC.exe in $innoDir" }

# 5. Compile.
$outPath = [System.IO.Path]::GetFullPath($Out)
$outDir = Split-Path -Parent $outPath
$outName = [System.IO.Path]::GetFileNameWithoutExtension($outPath)
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
if (Test-Path -LiteralPath $outPath) { Remove-Item -LiteralPath $outPath -Force }
$iss = Join-Path $PSScriptRoot 'windows/installer.iss'
& $isccPath /Qp "/DAppVersion=$v" "/DNumericVersion=$numericVersion" "/DBundleDir=$bundleDir" `
    "/DMaxRelPath=$maxRel" "/DOutputDir=$outDir" "/DOutputName=$outName" $iss
if ($LASTEXITCODE -ne 0) { Fail "ISCC exited with $LASTEXITCODE" }
if (-not (Test-Path -LiteralPath $outPath)) { Fail "ISCC made no $outPath" }
$size = (Get-Item -LiteralPath $outPath).Length
Write-Host ("Installer: {0} ({1:N1} MB)" -f $outPath, ($size / 1MB))
if ($size -lt 40MB -or $size -gt 1GB) { Fail "the installer size $size is not sane (40 MB to 1 GB)" }

# 6. Test: silent install into a temporary folder.
$installDir = Join-Path $work 'install\Pi Pocket Desktop'
$log = Join-Path $work 'install.log'
$p = Start-Process -FilePath $outPath -PassThru -Wait -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=`"$installDir`"", "/LOG=`"$log`"")
if ($p.ExitCode -ne 0) {
    if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log | Select-Object -Last 40 | Write-Host }
    Fail "the silent install failed with exit code $($p.ExitCode)"
}
$installedExe = Join-Path $installDir $ExeName
foreach ($rel in $required + @('pi-pocket-desktop.ico', 'stop-app.ps1', 'unins000.exe')) {
    if (-not (Test-Path -LiteralPath (Join-Path $installDir $rel) -PathType Leaf)) { Fail "the install has no $rel" }
}

# The installed .exe answers --version and ends; it never opens a window for it.
$versionOut = Join-Path $work 'version.txt'
$vp = Start-Process -FilePath $installedExe -ArgumentList '--version' -PassThru -NoNewWindow `
    -RedirectStandardOutput $versionOut -RedirectStandardError (Join-Path $work 'version.err')
if (-not $vp.WaitForExit(30000)) {
    Stop-Process -Id $vp.Id -Force -ErrorAction SilentlyContinue
    Fail "$ExeName --version did not end in 30 s"
}
$versionLine = (Get-Content -LiteralPath $versionOut -Raw).Trim()
Write-Host "Installed app: $versionLine"
if ($versionLine -ne "pi-pocket-desktop $v") { Fail "--version printed '$versionLine', want 'pi-pocket-desktop $v'" }

$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) "$AppName.lnk"
if (-not (Test-Path -LiteralPath $shortcut)) { Fail "no Start menu shortcut ($shortcut)" }
$target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
if ($target -ne $installedExe) { Fail "the Start menu shortcut opens '$target', want '$installedExe'" }

$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$($AppId)_is1"
if (-not (Test-Path -LiteralPath $uninstallKey)) { Fail "no entry in Installed apps ($uninstallKey)" }
$entry = Get-ItemProperty -LiteralPath $uninstallKey
if ($entry.DisplayVersion -ne $v) { Fail "Installed apps shows version '$($entry.DisplayVersion)', want '$v'" }

# The app as the Start menu opens it: no console window for it or for a process under it (the check of Pi Pocket's
# own windows.yml). The uninstall below then has to stop it and its server.
Start-Process -FilePath $shortcut
$started = $null
for ($try = 0; $try -lt 30 -and $null -eq $started; $try++) {
    Start-Sleep -Seconds 1
    $started = Get-CimInstance Win32_Process -Filter "Name = 'pi-pocket-desktop.exe'" |
        Where-Object { $_.ExecutablePath -eq $installedExe } | Select-Object -First 1
}
if ($null -eq $started) { Fail 'the Start menu shortcut started no pi-pocket-desktop.exe' }
Start-Sleep -Seconds 20
$ours = @(Get-CimInstance Win32_Process | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith($installDir + '\', [StringComparison]::OrdinalIgnoreCase) })
$ours | Format-Table ProcessId, ParentProcessId, Name -AutoSize
$consoles = @(Get-CimInstance Win32_Process -Filter "Name = 'conhost.exe' OR Name = 'WindowsTerminal.exe' OR Name = 'OpenConsole.exe'" |
    Where-Object { $ours.ProcessId -contains $_.ParentProcessId } |
    Where-Object { (Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).MainWindowHandle -ne 0 })
if ($consoles.Count -gt 0) { Fail 'a console window shows for Pi Pocket Desktop' }
foreach ($each in $ours | Where-Object { $_.Name -ne 'pi-pocket-desktop.exe' }) {
    if ((Get-Process -Id $each.ProcessId -ErrorAction SilentlyContinue).MainWindowHandle -ne 0) { Fail "$($each.Name) $($each.ProcessId) has a window" }
}
if ($null -eq (Get-Process -Id $started.ProcessId -ErrorAction SilentlyContinue)) {
    Write-Host "::warning::pi-pocket-desktop.exe ended in its first 20 seconds on the runner (no GPU?): the uninstall does not test the stop of a running app."
}

# 7. Test: the in-app update (UPD). The same update-helper.ps1 that the app embeds installs this setup silently over
# the installed, running copy, and starts the app again. The app quits itself in a real update: here its window closes.
$alive = Get-Process -Id $started.ProcessId -ErrorAction SilentlyContinue
$updateDir = Join-Path $work 'update-cache'
New-Item -ItemType Directory -Path $updateDir | Out-Null
$env:PPD_UPDATE_SETUP = $outPath
$env:PPD_UPDATE_SHA256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $outPath).Hash.ToLowerInvariant()
$env:PPD_UPDATE_VERSION = $v
$env:PPD_UPDATE_DIR = $installDir
$env:PPD_UPDATE_WAIT_PID = if ($alive) { "$($started.ProcessId)" } else { '0' }
$env:PPD_UPDATE_LOG = Join-Path $updateDir 'update-setup.log'
$env:PPD_UPDATE_RESULT = Join-Path $updateDir 'update-result.txt'
$helper = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe') -PassThru `
    -WorkingDirectory $updateDir -ArgumentList @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-WindowStyle', 'Hidden', '-File', "`"$(Join-Path $PSScriptRoot 'windows\update-helper.ps1')`"")
if ($alive) { [void]$alive.CloseMainWindow() }
if (-not $helper.WaitForExit(300000)) { Fail 'the update helper did not end in 5 minutes' }
$updateResult = @(Get-Content -LiteralPath $env:PPD_UPDATE_RESULT)
Write-Host "Update result: $($updateResult -join '; ')"
if ($updateResult -notcontains 'exit=0' -or -not (Select-String -LiteralPath $env:PPD_UPDATE_LOG -Pattern 'Installation process succeeded' -Quiet)) {
    Get-Content -LiteralPath $env:PPD_UPDATE_LOG -ErrorAction SilentlyContinue | Select-Object -Last 40 | Write-Host
    Fail 'the silent update over the installed copy failed'
}
foreach ($rel in $required + @('pi-pocket-desktop.ico', 'stop-app.ps1', 'unins000.exe')) {
    if (-not (Test-Path -LiteralPath (Join-Path $installDir $rel) -PathType Leaf)) { Fail "the update left no $rel" }
}
if (-not (Test-Path -LiteralPath $shortcut) -or (Get-ItemProperty -LiteralPath $uninstallKey).DisplayVersion -ne $v) {
    Fail 'the update lost the Start menu shortcut or the Installed apps entry'
}
$again = $null
for ($try = 0; $try -lt 30 -and $null -eq $again; $try++) {
    Start-Sleep -Seconds 1
    $again = Get-CimInstance Win32_Process -Filter "Name = 'pi-pocket-desktop.exe'" |
        Where-Object { $_.ExecutablePath -eq $installedExe -and $_.ProcessId -ne $started.ProcessId } | Select-Object -First 1
}
if ($null -eq $again -and $alive) { Fail 'the app did not start again after the update' }
if ($null -eq $again) { Write-Host '::warning::the app did not start again after the update (it did not run on the runner before either).' }

# 8. Test: silent uninstall. It stops the app, keeps the settings (a stand-in file), and removes the rest.
$settingsDir = Join-Path $env:APPDATA 'pi-pocket-rune'
$settingsMark = Join-Path $settingsDir 'package-windows-test.json'
New-Item -ItemType Directory -Force -Path $settingsDir | Out-Null
Set-Content -LiteralPath $settingsMark -Value '{}'
$u = Start-Process -FilePath (Join-Path $installDir 'unins000.exe') -PassThru -Wait -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')
if ($u.ExitCode -ne 0) { Fail "the silent uninstall failed with exit code $($u.ExitCode)" }
# The uninstaller runs a copy of itself from %TEMP% and can end after the first process.
$deadline = (Get-Date).AddSeconds(120)
while ((Test-Path -LiteralPath $installDir) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
if (Test-Path -LiteralPath $installDir) { Fail "the uninstall left $installDir" }
if (Test-Path -LiteralPath $shortcut) { Fail "the uninstall left the Start menu shortcut" }
if (Test-Path -LiteralPath $uninstallKey) { Fail "the uninstall left the Installed apps entry" }
if (-not (Test-Path -LiteralPath $settingsMark)) { Fail "the silent uninstall deleted the settings folder" }
Remove-Item -LiteralPath $settingsMark -Force
Remove-Item -LiteralPath $work -Recurse -Force

$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $outPath).Hash.ToLower()
Write-Host "Installer checks passed. SHA-256 $hash  $([System.IO.Path]::GetFileName($outPath))"
