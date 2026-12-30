# SPDX-License-Identifier: AGPL-3.0-only
# Walks the published Windows files of a release on a throwaway CI machine: it installs and removes
# the program, so never run it on a computer in use.
#   smoke_published.ps1 -Tag v2.1.4 [-From v2.1.3]
param([Parameter(Mandatory)][string]$Tag, [string]$From = 'v2.1.3')
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'only for a throwaway CI machine' }
$repo = 'datadrivenconstruction/OpenConstructionDesign'
$ver = $Tag.TrimStart('v')
$root = (Get-Location).Path
$out = Join-Path $root 'smoke'
$dl = Join-Path $root 'dl'
$work = Join-Path $env:USERPROFILE 'Documents\Projets été 1'   # spaces and non-ASCII on purpose
New-Item -ItemType Directory -Force $out, $dl, $work | Out-Null
$app = Join-Path $env:LOCALAPPDATA 'Programs\OpenConstructionDesign'
$data = Join-Path $env:APPDATA 'ddc-editor'
$prefs = Join-Path $data 'prefs.txt'
$script:bad = @()

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
'@
[Win]::SetProcessDPIAware() | Out-Null

function Say($m) { Write-Host $m; Add-Content (Join-Path $out 'results.txt') $m -Encoding utf8 }
function Check($what, $ok, $detail = '') {
    if ($ok) { Say "ok    $what $detail" } else { Say "FAIL  $what $detail"; $script:bad += $what }
}
function Save-Screen($name) {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $bmp.Save((Join-Path $out "$name.png")); $g.Dispose(); $bmp.Dispose()
}
# the window of a running ddc-app, then a picture of the screen with it in front
function Watch-Window($name) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $p = $null
    while ($watch.Elapsed.TotalSeconds -lt 120) {
        $p = Get-Process ddc-app -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
        if ($p) { break }
        Start-Sleep -Milliseconds 250
    }
    if (-not $p) { Save-Screen $name; Check "$name window appears" $false; return $null }
    $secs = [math]::Round($watch.Elapsed.TotalSeconds, 1)
    Start-Sleep 20
    $p.Refresh()
    [Win]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    Start-Sleep 2
    Save-Screen $name
    $r = New-Object Win+R
    [Win]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
    Check "$name window appears" (-not $p.HasExited) "after $secs s, $($r.Rt - $r.L)x$($r.B - $r.T), title '$($p.MainWindowTitle)', responding=$($p.Responding)"
    return $p
}
function Stop-App {
    $all = @(Get-Process ddc-app -ErrorAction SilentlyContinue)
    foreach ($p in $all) { $p.CloseMainWindow() | Out-Null }
    for ($i = 0; $i -lt 40 -and (Get-Process ddc-app -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 500 }
    $left = @(Get-Process ddc-app -ErrorAction SilentlyContinue)
    if ($left) { Save-Screen "close-blocked"; Say "note  ddc-app did not close on its own, stopped"; $left | Stop-Process -Force; Start-Sleep 2 }
}
function Get-Release($t) {
    $d = Join-Path $dl $t
    New-Item -ItemType Directory -Force $d | Out-Null
    gh release download $t --repo $repo --dir $d --clobber -p AV-SCAN.txt -p '*-windows-x64-setup.exe' -p '*-windows-x64.zip'
    if ($LASTEXITCODE -ne 0) { throw "download of $t failed" }
    # AV-SCAN.txt carries the hashes of every release; SHA256SUMS.txt is added by hand
    $sums = Get-Content (Join-Path $d 'AV-SCAN.txt') | Where-Object { $_ -match '^file: ' }
    $listed = gh release view $t --repo $repo --json assets -q '.assets[].name'
    Check "$t has SHA256SUMS.txt" (@($listed) -contains 'SHA256SUMS.txt')
    foreach ($f in Get-ChildItem $d -File | Where-Object Name -ne 'AV-SCAN.txt') {
        $h = (Get-FileHash $f.FullName -Algorithm SHA256).Hash.ToLower()
        $line = @($sums | Where-Object { $_ -match "^file: $([regex]::Escape($f.Name)) \|" })
        Check "$t checksum $($f.Name)" ($line.Count -eq 1 -and $line[0].EndsWith("sha256=$h")) "$h"
    }
    return $d
}
function Install($dir, $log) {
    $setup = (Get-ChildItem $dir -Filter *-setup.exe).FullName
    $p = Start-Process $setup -Wait -PassThru -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER', '/TASKS=desktopicon,assoc', "/LOG=$out\$log.log"
    Check "$log setup exit code" ($p.ExitCode -eq 0) "$($p.ExitCode)"
}
function Uninstall($log) {
    $p = Start-Process "$app\unins000.exe" -Wait -PassThru -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$out\$log.log"
    for ($i = 0; $i -lt 30 -and (Test-Path "$app\ddc-app.exe"); $i++) { Start-Sleep 1 }
    $desk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'OpenConstructionDesign.lnk'
    $left = @("$app\ddc-app.exe", $desk, 'HKCU:\Software\Classes\.ddc', 'HKCU:\Software\Classes\OpenConstructionDesign.Project') | Where-Object { Test-Path $_ }
    Check "$log uninstall" ($p.ExitCode -eq 0 -and -not $left) "exit $($p.ExitCode) left: $left"
}
function Registered-Version {
    (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6F1D2B7A-3C4E-4B8A-9D52-0DC0F5E1A7C3}_is1' -ErrorAction SilentlyContinue).DisplayVersion
}
# runs a console command of the installed program, its output in the log
function Run-Tool($what, $exe, [string[]]$argv) {
    $log = Join-Path $out 'tools.log'
    $p = Start-Process $exe -ArgumentList ($argv | ForEach-Object { '"{0}"' -f $_ }) -NoNewWindow -PassThru -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
    $null = $p.Handle
    if (-not $p.WaitForExit(300000)) { $p.Kill(); Check $what $false 'no answer in 300 s'; return '' }
    $text = (@(Get-Content "$log.out", "$log.err" -Encoding utf8) -join "`n")
    Add-Content $log "## $what`n$text" -Encoding utf8
    Check $what ($p.ExitCode -eq 0) "exit $($p.ExitCode)"
    return $text
}

$new = Get-Release $Tag
$old = Get-Release $From
Remove-Item Env:GH_TOKEN -ErrorAction SilentlyContinue   # not for the programs started below

# --- A: clean install of the new version
Install $new 'install-new'
Check 'installed version' ((Registered-Version) -eq $ver) (Registered-Version)
$v = Run-Tool 'ddc --version' "$app\ddc.exe" @('--version')
Check 'ddc says the version' ($v -match [regex]::Escape($ver)) $v
Start-Process "$app\ddc-app.exe" -WorkingDirectory $env:USERPROFILE
$null = Watch-Window '1-first-start'
Stop-App

$sample = Join-Path $work 'maison témoin.ddc'
$saved = Join-Path $work 'maison témoin copie.ddc'
Run-Tool 'sample project made' "$app\ddc.exe" @('run', '--new', (Join-Path $root 'examples\small_house.lua'), '--out', $sample) | Out-Null
Run-Tool 'sample opens, saves, reopens' "$app\ddc-app.exe" @('--file', $sample, '--save', $saved) | Out-Null
Check 'saved copy exists' (Test-Path $saved)

# the wizard would keep the file waiting: from here on the program has been set up once
New-Item -ItemType Directory -Force $data | Out-Null
$kept = @(Get-Content $prefs -ErrorAction SilentlyContinue | Where-Object { $_ -notmatch '^onboarded[ =]' })
$sep = if (($kept -join "`n") -match '(?m)^[a-z_0-9]+=') { '=' } else { ' ' }
Set-Content $prefs (@($kept) + "onboarded${sep}1") -Encoding utf8NoBOM

# what a double click does
Start-Process $sample
$p = Watch-Window '2-double-click-ddc'
if ($p) {
    $cmd = (Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)").CommandLine
    Check 'the .ddc is opened by the installed program' ($cmd -like "*$app\ddc-app.exe*" -and $cmd -like '*maison témoin.ddc*') $cmd
}
Stop-App
Uninstall 'uninstall-new'
Check 'project kept after uninstall' ((Test-Path $sample) -and (Test-Path $saved))

# --- B: the previous version, used, then the new one over it
Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $data | Out-Null
Set-Content $prefs "onboarded${sep}1", "lang${sep}de" -Encoding utf8NoBOM
Install $old 'install-previous'
# a file of a newer format is refused by the previous version: it makes the project it is to open
$sample = Join-Path $work 'maison témoin ancien.ddc'
Run-Tool 'sample made by the previous version' "$app\ddc.exe" @('run', '--new', (Join-Path $root 'examples\small_house.lua'), '--out', $sample) | Out-Null
Start-Process $sample
$null = Watch-Window '3-previous-version'
Stop-App
$before = @(Get-Content $prefs -Encoding utf8)
$recentBefore = @($before | Where-Object { $_ -match '^recent' })
Check 'previous version lists the project as recent' (($recentBefore -join ' ') -like '*maison témoin*') ($recentBefore -join ' | ')

Install $new 'update-over-previous'
Check 'version after update' ((Registered-Version) -eq $ver) (Registered-Version)
$after = @(Get-Content $prefs -Encoding utf8)
Check 'update leaves the settings file alone' (($after -join "`n") -ceq ($before -join "`n"))
Start-Process "$app\ddc-app.exe" -WorkingDirectory $env:USERPROFILE
$null = Watch-Window '4-after-update-start'
Stop-App
$after = @(Get-Content $prefs -Encoding utf8)
Check 'language kept' ($after -contains "lang${sep}de")
Check 'recent project kept' (($after -match '^recent') -join ' ' -like '*maison témoin*')
Start-Process $sample
$null = Watch-Window '5-after-update-double-click'
Stop-App
Uninstall 'uninstall-updated'
Check 'project kept after update and uninstall' ((Test-Path $sample) -and (Test-Path $saved))
Check 'settings kept after uninstall' (Test-Path $prefs)

# --- C: the portable ZIP, from a folder with spaces and non-ASCII letters
$zip = (Get-ChildItem $new -Filter *-windows-x64.zip).FullName
$portable = Join-Path $work 'portable é'
Expand-Archive $zip $portable -Force
$exe = (Get-ChildItem $portable -Recurse -Filter ddc-app.exe | Select-Object -First 1).FullName
Check 'ZIP holds ddc-app.exe' ([bool]$exe) $exe
if ($exe) {
    Start-Process $exe -ArgumentList ('"{0}"' -f $sample)
    $null = Watch-Window '6-portable-zip'
    Stop-App
    $z = Run-Tool 'portable ddc --version' (Join-Path (Split-Path $exe) 'ddc.exe') @('--version')
    Check 'portable version' ($z -match [regex]::Escape($ver)) $z
}

Get-ChildItem $data -ErrorAction SilentlyContinue | Where-Object Name -like '*.log' | Copy-Item -Destination $out
Copy-Item $prefs (Join-Path $out 'prefs-at-end.txt') -ErrorAction SilentlyContinue
if ($script:bad) { Say "FAILED: $($script:bad -join '; ')"; exit 1 }
Say 'ALL OK'
