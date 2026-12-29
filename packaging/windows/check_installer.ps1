# SPDX-License-Identifier: AGPL-3.0-only
# Proves the installer and the exe resources with the real program on a throwaway CI machine.
# It installs, starts and removes the program, so never run it on a computer in use.
#   check_installer.ps1 -Setup out\...-setup.exe -Version 2.1.5 -Previous old\...-setup.exe
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Version, [Parameter(Mandatory)][string]$Previous)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'only for a throwaway CI machine' }
$Setup = (Resolve-Path $Setup).Path
$Previous = (Resolve-Path $Previous).Path
$out = Join-Path (Get-Location).Path 'installer-check'
New-Item -ItemType Directory -Force $out | Out-Null
$app = Join-Path $env:LOCALAPPDATA 'Programs\OpenConstructionDesign'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6F1D2B7A-3C4E-4B8A-9D52-0DC0F5E1A7C3}_is1'
$company = 'DataDrivenConstruction UG (haftungsbeschränkt)'
$quiet = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER'
$script:bad = @()

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
  public static extern uint ExtractIconEx(string file, int index, IntPtr[] large, IntPtr[] small, uint n);
}
'@
[Win]::SetProcessDPIAware() | Out-Null

function Check($what, $ok, $detail = '') {
    $line = '{0}  {1} {2}' -f $(if ($ok) { 'ok  ' } else { 'FAIL' }), $what, $detail
    Write-Host $line
    Add-Content (Join-Path $out 'results.txt') $line -Encoding utf8
    if (-not $ok) { $script:bad += $what }
}
function Save-Screen($name) {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $bmp.Save((Join-Path $out "$name.png")); $g.Dispose(); $bmp.Dispose()
}
# the visible window of a running setup or uninstaller (both work from a .tmp copy of themselves)
function Wait-SetupWindow($Tries = 120) {
    for ($i = 0; $i -lt $Tries; $i++) {
        $p = Get-Process | Where-Object { $_.MainWindowHandle -ne 0 -and ($_.Name -like '*setup*' -or $_.Name -like '_iu*' -or $_.Name -like '*.tmp') } | Select-Object -First 1
        if ($p) { Start-Sleep 2; $p.Refresh(); [Win]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; return $p }
        Start-Sleep -Milliseconds 500
    }
}
function Stop-Setup {
    # an uninstaller left at its message keeps unins000.exe open: the next removal then fails
    Get-Process | Where-Object { $_.Name -like '*setup*' -or $_.Name -like '_iu*' -or $_.Name -like '_unins*' -or $_.Name -like 'unins*' } | Stop-Process -Force
    Start-Sleep 2
}
function Run-Setup($log, [string[]]$more = @()) {
    $p = Start-Process $Setup -PassThru -ArgumentList ($quiet + $more + "/LOG=$out\$log.log")
    $null = $p.Handle
    if (-not $p.WaitForExit(300000)) { $p.Kill(); throw "$log did not end" }
    return $p.ExitCode
}
function Run-Uninstall($log) {
    $p = Start-Process "$app\unins000.exe" -Wait -PassThru -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$out\$log.log"
    Start-Sleep 8
    return $p.ExitCode
}
function State { Get-ChildItem $app -File | Sort-Object Name | ForEach-Object { '{0} {1}' -f $_.Name, (Get-FileHash $_.FullName).Hash } }

# --- 1: icon and version of the built program and of the installer
function Test-Resources($file, $name) {
    $v = (Get-Item $file).VersionInfo
    Check "$name publisher" ($v.CompanyName.Trim() -ceq $company) "'$($v.CompanyName)'"
    Check "$name product" ($v.ProductName.Trim() -ceq 'OpenConstructionDesign') "'$($v.ProductName)'"
    Check "$name version" ($v.ProductVersion.Trim() -ceq $Version) "'$($v.ProductVersion)'"
    Check "$name copyright" ($v.LegalCopyright -like '*Artem Boiko*') "'$($v.LegalCopyright)'"
    Check "$name has an icon" ([Win]::ExtractIconEx($file, -1, $null, $null, 0) -ge 1)
    $ico = [System.Drawing.Icon]::ExtractAssociatedIcon($file)
    $ico.ToBitmap().Save((Join-Path $out "icon-$name.png")); $ico.Dispose()
}
Test-Resources $Setup 'setup'
# --- an update over the published version, which named another publisher: still one entry
function Entries {
    'HKCU:', 'HKLM:' | ForEach-Object { Get-ItemProperty "$_\Software\Microsoft\Windows\CurrentVersion\Uninstall\*", "$_\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*" -ErrorAction SilentlyContinue } |
        Where-Object { $_.DisplayName -like 'OpenConstructionDesign*' }
}
$p = Start-Process $Previous -Wait -PassThru -ArgumentList ($quiet + '/TASKS=desktopicon,assoc')
Check 'previous version installed' ($p.ExitCode -eq 0 -and @(Entries).Count -eq 1) "exit $($p.ExitCode), publisher '$((Entries).Publisher)'"
$code = Run-Setup 'install' '/TASKS=desktopicon,assoc'
Check 'install exit code' ($code -eq 0) $code
Test-Resources "$app\ddc-app.exe" 'ddc-app'
$all = @(Entries)
Check 'one entry after the update' ($all.Count -eq 1) "$($all.Count)"
Check 'publisher in Installed apps' ((Get-ItemProperty $key).Publisher -ceq $company) (Get-ItemProperty $key).Publisher
Check 'new version in Installed apps' ((Get-ItemProperty $key).DisplayVersion -ceq $Version) (Get-ItemProperty $key).DisplayVersion
Test-Resources "$app\ddc.exe" 'ddc'

# --- 3: the program is running while an update and an uninstall are tried
$run = Start-Process "$app\ddc-app.exe" -PassThru -WorkingDirectory $env:USERPROFILE
Start-Sleep 20
Check 'program is running' (-not $run.HasExited)
$before = State
$code = Run-Setup 'update-while-running'
$log = Get-Content "$out\update-while-running.log" -Raw
Check 'update while running is refused' ($code -ne 0) "exit $code"
Check 'update says why' ($log -match 'OpenConstructionDesign is currently running')
Check 'update left every file as it was' (((State) -join "`n") -ceq ($before -join "`n"))
Check 'update did not close the program' (-not $run.HasExited)
Start-Process $Setup -ArgumentList '/CURRENTUSER'
$w = Wait-SetupWindow
# the pages before the copy: Enter goes on until the message stands
for ($i = 1; $i -le 4 -and $w; $i++) { [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 3; Save-Screen "running-update-$i" }
Stop-Setup
Check 'interactive update left every file as it was' (((State) -join "`n") -ceq ($before -join "`n"))
$null = Run-Uninstall 'uninstall-while-running'
Check 'uninstall while running removes nothing' (((State) -join "`n") -ceq ($before -join "`n"))
Check 'uninstall did not close the program' (-not $run.HasExited)
Start-Process "$app\unins000.exe"
if (Wait-SetupWindow) { [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 3; Save-Screen 'running-uninstall' }
Stop-Setup

$run.CloseMainWindow() | Out-Null
if (-not $run.WaitForExit(20000)) { $run.Kill(); $run.WaitForExit() }
$code = Run-Setup 'update-after-close'
Check 'update after closing works' ($code -eq 0) "exit $code"
$code = Run-Uninstall 'uninstall-closed'
Check 'uninstall after closing works' (-not (Test-Path "$app\ddc-app.exe")) "exit $code"

# --- 2: the installer speaks other languages; the tasks page holds the translated file association
$english = $null
foreach ($lang in 'en', 'de', 'fr', 'ja', 'ar', 'zh') {
    Start-Process $Setup -ArgumentList '/CURRENTUSER', "/LANG=$lang"
    $w = Wait-SetupWindow
    if (-not $w) { Check "setup window in $lang" $false; continue }
    $title = $w.MainWindowTitle
    if ($lang -eq 'en') { $english = $title }
    Save-Screen "lang-$lang-1"
    for ($i = 2; $i -le 3; $i++) { [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 2; Save-Screen "lang-$lang-$i" }
    Stop-Setup
    # a language the compiler does not ship (zh in some versions) is not offered: say it, do not fail
    if ($lang -eq 'zh' -and $title -ceq $english) { Check 'note: no Chinese in this Inno Setup' $true $title }
    elseif ($lang -ne 'en') { Check "setup speaks $lang" ($title -cne $english) "'$title'" }
}
$code = Run-Setup 'install-german' '/LANG=de', '/TASKS=desktopicon,assoc'
$start = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
$links = @(Get-ChildItem $start -Filter '*OpenConstructionDesign*.lnk' | ForEach-Object Name)
Check 'German install, one translated uninstall entry' ($code -eq 0 -and $links.Count -eq 2 -and $links -notcontains 'Uninstall OpenConstructionDesign.lnk') ($links -join ', ')
$null = Run-Uninstall 'uninstall-german'
Check 'the removal leaves no program folder' (-not (Test-Path $app)) ((Get-ChildItem $app -Force -ErrorAction SilentlyContinue).Name -join ', ')

# --- every window a person sees from the double click to the removal, one picture each
function Walk($file, $name, $first) {
    $log = "$out\$name.log"
    Start-Process $file -ArgumentList "/LOG=$log"
    for ($i = 1; $i -le 12; $i++) {
        $w = Wait-SetupWindow -Tries 40
        if (-not $w) { return }
        # no key while files are copied or removed: Enter would press Cancel
        $text = Get-Content $log -Raw -ErrorAction SilentlyContinue
        if ($text -match 'Starting the (un)?installation process' -and $text -notmatch 'nstallation process succeeded') {
            Save-Screen "$name-$i-working"
            for ($j = 0; $j -lt 150 -and (Get-Content $log -Raw) -notmatch 'nstallation process succeeded'; $j++) { Start-Sleep 2 }
            Start-Sleep 3
        }
        Save-Screen "$name-$i"
        Write-Host "$name-$i '$($w.MainWindowTitle)'"
        # the confirmation of a removal has No preselected
        [System.Windows.Forms.SendKeys]::SendWait($(if ($i -eq 1) { $first } else { '{ENTER}' }))
        Start-Sleep 5
    }
}
Walk $Setup 'wizard' '{ENTER}'
Check 'the wizard installs with Enter alone' ((Test-Path "$app\ddc-app.exe") -and (Test-Path $key))
Get-Process ddc-app -ErrorAction SilentlyContinue | Stop-Process -Force
Stop-Setup
Walk "$app\unins000.exe" 'wizard-remove' 'y'
Check 'the wizard removes the program' (-not (Test-Path "$app\ddc-app.exe"))
Stop-Setup

if ($script:bad) { Write-Host "FAILED: $($script:bad -join '; ')"; exit 1 }
Write-Host 'ALL OK'
