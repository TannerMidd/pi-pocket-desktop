<#
.SYNOPSIS
Builds the per-user Windows installer of Pi Pocket Desktop from the staged release bundle, then
tests it: a silent install, `--version`, the Start menu shortcut, the uninstall entry, a silent
uninstall. Any wrong result fails the script (and the workflow job).

.EXAMPLE
./scripts/package-windows.ps1 -Bundle dist\pi-pocket-desktop-windows-x64 -Version 0.1.0-alpha.1 -Out dist\pi-pocket-desktop-windows-x64-setup.exe

.NOTES
Needs Inno Setup 6.3 or later (ISCC.exe) and ImageMagick (`magick`, for the .ico from the SVG):
both are on GitHub's windows-latest image. -ChecksOnly runs only the bundle and .exe checks
(they also run on Linux or macOS PowerShell).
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

function Fail([string] $Message) {
    throw "package-windows: $Message"
}

# The subsystem and the imported DLL names of a PE32+ (x64) file.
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
    [pscustomobject]@{ Subsystem = [int]$subsystem; Imports = $imports }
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

# 4. The icon, from the repository SVG.
$work = Join-Path ([System.IO.Path]::GetTempPath()) "ppd-installer-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $work | Out-Null
$ico = Join-Path $work 'pi-pocket-desktop.ico'
$magick = Get-Command magick -ErrorAction SilentlyContinue
if (-not $magick) { Fail 'ImageMagick (magick) is not on PATH' }
& $magick.Source -background none -density 768 (Join-Path $bundleDir 'assets/pi-pocket-desktop.svg') `
    -define 'icon:auto-resize=256,128,64,48,32,24,16' $ico
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $ico) -or (Get-Item -LiteralPath $ico).Length -lt 10KB) {
    Fail 'magick did not make the .ico'
}

# 5. Compile.
$iscc = Get-Command ISCC.exe -ErrorAction SilentlyContinue
$isccPath = if ($iscc) { $iscc.Source } else { Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe' }
if (-not (Test-Path -LiteralPath $isccPath)) { Fail "Inno Setup is not installed ($isccPath)" }
$outPath = [System.IO.Path]::GetFullPath($Out)
$outDir = Split-Path -Parent $outPath
$outName = [System.IO.Path]::GetFileNameWithoutExtension($outPath)
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
if (Test-Path -LiteralPath $outPath) { Remove-Item -LiteralPath $outPath -Force }
$iss = Join-Path $PSScriptRoot 'windows/installer.iss'
& $isccPath /Q "/DAppVersion=$v" "/DNumericVersion=$numericVersion" "/DBundleDir=$bundleDir" `
    "/DIconFile=$ico" "/DMaxRelPath=$maxRel" "/O$outDir" "/F$outName" $iss
if ($LASTEXITCODE -ne 0) { Fail "ISCC failed with exit code $LASTEXITCODE" }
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

# 7. Test: silent uninstall. It keeps the settings (a stand-in file) and removes the rest.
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
