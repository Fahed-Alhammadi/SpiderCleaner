<#
Tries the Windows installer of a release on the Windows test VM. Run it there over SSH (PowerShell 7):

  pwsh -File scripts\release-trial-windows.ps1 -Installer C:\path\SpiderCleaner_X.Y.Z_x64-setup.exe -Out C:\work\SpiderCleaner\_vm\shots

What it does, in the signed-in desktop session through the GUI helper (C:\tools\gui-helper), holding
C:\work\_gui.lock all the time:
  1. Refuses when SpiderCleaner is already installed for this user: that would be somebody's own install.
  2. Installs silently for the current user, into the default place (%LOCALAPPDATA%\SpiderCleaner), and checks the
     files, the entry under HKCU (not HKLM) and the Start menu shortcut.
  3. Starts the installed app, reads the list of applications from its window (Playwright on the WebView2 debug
     port, a test-only setting) and saves a picture.
  4. Stops the app and removes SpiderCleaner with its own uninstaller.
  5. Says what is left, then removes the app's own data folders, as the rules of the test VM ask.

The app is a release build: its list shows the programs of the VM. The trial only reads the list. It presses
nothing that changes anything.

Never run this on a computer you use.
#>
param(
  [Parameter(Mandatory)] [string]$Installer,
  [Parameter(Mandatory)] [string]$Out,
  [int]$Port = 9233
)
$ErrorActionPreference = 'Stop'
$gui = 'C:\tools\gui-helper\gui.ps1'
$lock = 'C:\work\_gui.lock'
$id = 'io.spidercleaner.desktop'
$dir = Join-Path $env:LOCALAPPDATA 'SpiderCleaner'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SpiderCleaner'
# The installer's own key (folder and language). Its uninstaller removes it (src-tauri/windows/hooks.nsh).
$vendorKey = 'HKCU:\Software\Fahed Alhammadi\SpiderCleaner'
$dataDirs = @((Join-Path $env:APPDATA $id), (Join-Path $env:LOCALAPPDATA $id))
$shortcuts = @(
  (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SpiderCleaner.lnk'),
  (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SpiderCleaner\SpiderCleaner.lnk'),
  (Join-Path ([Environment]::GetFolderPath('Desktop')) 'SpiderCleaner.lnk')
)
function Ok($text) { "ok: $text" }
function Fail($text) { throw "FAILED: $text" }
function Gui([string]$command, [int]$timeout = 120) {
  $result = & $gui -Command $command -Timeout $timeout
  if ($LASTEXITCODE -ne 0) { Fail "the GUI helper: $command" }
  $result
}

if (-not (Test-Path $Installer)) { Fail "no installer at $Installer" }
if ((Test-Path $key) -or (Test-Path $dir)) { Fail 'SpiderCleaner is already installed for this user. Not touching it.' }
# A data folder with something in it belongs to somebody. An empty one is what an earlier test left behind.
foreach ($d in $dataDirs) {
  if (Test-Path $d) {
    if (Get-ChildItem $d -Recurse -Force | Select-Object -First 1) { Fail "$d exists already and is not empty. Not touching it." }
    "note: $d was there before the trial, empty"
  }
}
if (Test-Path $lock) { Fail "another GUI test holds ${lock}: $(Get-Content $lock -Raw)" }
New-Item -ItemType Directory -Force $Out | Out-Null
"SpiderCleaner release trial, started $(Get-Date -Format s)" | Set-Content $lock
$appPid = $null
try {
  # 2. Install.
  Gui "Start-Process -FilePath '$Installer' -ArgumentList '/S' -Wait" 300 | Out-Null
  $exe = Join-Path $dir 'spidercleaner.exe'
  $uninstaller = Join-Path $dir 'uninstall.exe'
  foreach ($f in $exe, $uninstaller) { if (-not (Test-Path $f)) { Fail "$f is missing after the install" } }
  $entry = Get-ItemProperty $key
  if (Test-Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SpiderCleaner') { Fail 'the install wrote an entry for all users (HKLM)' }
  if ($entry.InstallLocation.Trim('"').TrimEnd('\') -ne $dir) { Fail "InstallLocation is $($entry.InstallLocation), not $dir" }
  Ok "installed $($entry.DisplayName) $($entry.DisplayVersion) by $($entry.Publisher) into $dir, entry under HKCU only"
  "note: files: $((Get-ChildItem $dir -Recurse -File | ForEach-Object { $_.FullName.Substring($dir.Length + 1) + ' (' + $_.Length + ')' }) -join ', ')"
  "note: uninstall command: $($entry.UninstallString)"
  $found = $shortcuts | Where-Object { Test-Path $_ }
  if (-not $found) { Fail 'no Start menu shortcut' }
  Ok "shortcuts: $($found -join ', ')"
  $signature = Get-AuthenticodeSignature $exe
  "note: Authenticode signature of the program: $($signature.Status) (not code signed, as decided)"

  # 3. Start and read the list.
  $appPid = [int]((Gui "(Start-GuiApp -Path '$exe' -WebViewDebugPort $Port)" 60) | Select-Object -Last 1)
  $shot = Join-Path $Out 'release-trial-windows.png'
  $script = Join-Path $env:TEMP 'spidercleaner-release-trial.mjs'
  @"
import { attach, pageOf } from 'file:///C:/tools/playwright/webview.mjs';
const browser = await attach($Port, { timeout: 60000 });
const page = await pageOf(browser);
await page.waitForSelector('h1', { timeout: 30000 });
await page.waitForSelector('table.table tbody tr', { timeout: 60000 });
const rows = await page.locator('table.table tbody tr .cell-title').allTextContents();
const sample = await page.getByText('sample', { exact: false }).count();
console.log(JSON.stringify({ url: page.url(), heading: await page.locator('h1').first().textContent(), rows: rows.length, first: rows.slice(0, 5), own: rows.filter((r) => /spidercleaner/i.test(r)), sampleWords: sample }));
await page.screenshot({ path: String.raw``$shot`` });
await browser.close();
"@ | Set-Content $script -Encoding utf8
  $json = node $script
  Remove-Item $script -Force
  if ($LASTEXITCODE -ne 0) { Fail 'the window could not be read' }
  $seen = $json | Select-Object -Last 1 | ConvertFrom-Json
  if ($seen.rows -lt 1) { Fail 'the list of applications is empty' }
  Ok "the window opened ($($seen.url)), heading '$($seen.heading)', $($seen.rows) applications listed, first: $($seen.first -join ' | ')"
  "note: rows that name SpiderCleaner itself: $(@($seen.own).Count); texts with the word 'sample': $($seen.sampleWords)"
  Ok "picture: $shot"
}
finally {
  # 4. Stop and uninstall, also after a failure, so nothing stays installed.
  try {
    if ($appPid) { Stop-Process -Id $appPid -Force -ErrorAction SilentlyContinue }
    Get-Process -Name spidercleaner -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" } | Stop-Process -Force
    Start-Sleep 2
    if (Test-Path (Join-Path $dir 'uninstall.exe')) {
      # The uninstaller copies itself to a temporary folder and returns at once: wait for the folder to go.
      & $gui -Command "Start-Process -FilePath '$(Join-Path $dir 'uninstall.exe')' -ArgumentList '/S' -Wait" -Timeout 120 | Out-Null
      foreach ($i in 1..60) { if (-not (Test-Path $dir)) { break }; Start-Sleep 1 }
    }
    $left = @()
    if (Test-Path $dir) { $left += $dir }
    if (Test-Path $key) { $left += $key }
    if (Test-Path $vendorKey) { $left += $vendorKey }
    $left += $shortcuts | Where-Object { Test-Path $_ }
    if ($left) { "FAILED: the uninstaller left: $($left -join ', ')" } else { Ok 'its own uninstaller removed the program folder, the entry under HKCU, the shortcuts and the key of the installer' }
    # 5. The data of the app is kept by a silent uninstall (the installer's box "Delete the application data"
    # is not ticked). The test VM must be left clean, so it goes now.
    foreach ($d in $dataDirs) {
      if (Test-Path $d) {
        "note: kept by the uninstaller: $d ($((Get-ChildItem $d -Recurse -File -ErrorAction SilentlyContinue | Measure-Object).Count) files)"
        Remove-Item $d -Recurse -Force
      }
    }
    $still = @($dir, $key, $vendorKey) + $dataDirs + $shortcuts | Where-Object { Test-Path $_ }
    if ($still) { "FAILED: still there: $($still -join ', ')" } else { Ok 'nothing of SpiderCleaner is left on this machine' }
  }
  finally { Remove-Item $lock -Force -ErrorAction SilentlyContinue }
}
