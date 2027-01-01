<#
Installs and opens the Windows installer of a release before it is published. For a hosted runner only: it
installs the real SpiderCleaner, and the app lists the programs of the computer it runs on.

  pwsh -File scripts/release-files-windows.ps1 -New FOLDER -Old FOLDER -Version X.Y.Z -Playwright FOLDER

New holds the installer about to be published, Old the one of the release before, Playwright a folder whose
node_modules has playwright-core. The release workflow runs this (job check-windows of
.github/workflows/release.yml). On the Windows test machine the same is done by release-trial-windows.ps1, which
needs that machine's helper for its desktop.
  1. Installs the version before and opens it. In its window, automatic updates are switched off and the
     appearance is set to dark: a real change of the settings, made by the version before.
  2. Installs the new version over it and opens it: the version in About is the new one, both settings are as
     they were chosen, the list of applications is read, and the details of one application open. A second start
     makes no second copy. The files the version before had made are still there.
  3. Removes it with its own uninstaller and looks whether program, entry, shortcut and the installer's own key
     are gone.
It uninstalls nothing but SpiderCleaner itself.
#>
param(
  [Parameter(Mandatory)] [string]$New,
  [Parameter(Mandatory)] [string]$Old,
  [Parameter(Mandatory)] [string]$Version,
  [Parameter(Mandatory)] [string]$Playwright,
  [int]$Port = 9235
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'for a hosted runner only: this installs the real SpiderCleaner' }
$id = 'io.spidercleaner.desktop'
$dir = Join-Path $env:LOCALAPPDATA 'SpiderCleaner'
$exe = Join-Path $dir 'spidercleaner.exe'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SpiderCleaner'
# The installer's own key (folder and language). Up to 0.2.4 the uninstaller left it behind.
$vendorKey = 'HKCU:\Software\Fahed Alhammadi\SpiderCleaner'
$dataDirs = @((Join-Path $env:APPDATA $id), (Join-Path $env:LOCALAPPDATA $id))
$settingsFile = Join-Path $env:APPDATA "$id\settings.json"
$pictures = Join-Path $env:RUNNER_TEMP 'pictures'
New-Item -ItemType Directory -Force $pictures | Out-Null
function Ok($text) { Write-Host "ok: $text" }
function Fail($text) { throw "FAILED: $text" }
function Running { @(Get-Process -Name spidercleaner -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) }
if ((Test-Path $dir) -or (Test-Path $key)) { Fail 'SpiderCleaner is already on this computer' }

function Install([string]$folder) {
  $found = @(Get-ChildItem $folder -Filter 'SpiderCleaner_*_x64-setup.exe')
  if ($found.Count -ne 1) { Fail "expected one installer in $folder, found $($found.Count)" }
  $run = Start-Process -FilePath $found[0].FullName -ArgumentList '/S' -Wait -PassThru
  if ($run.ExitCode -ne 0) { Fail "$($found[0].Name) ended with $($run.ExitCode)" }
  if (-not (Test-Path $exe)) { Fail "$exe is missing after the install" }
  $entry = (Get-ItemProperty $key).DisplayVersion
  if ($found[0].Name -ne "SpiderCleaner_${entry}_x64-setup.exe") { Fail "the entry says $entry after $($found[0].Name)" }
  if (Test-Path 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SpiderCleaner') { Fail 'the install wrote an entry for all users' }
  $entry
}

$driver = Join-Path $env:RUNNER_TEMP 'release-files-window.mjs'
@'
import { createRequire } from 'node:module';
const [, , playwright, port, step, version, picture] = process.argv;
const { chromium } = createRequire(playwright + '/')('playwright-core');
let browser;
for (let i = 0; ; i += 1) {
  try { browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`); break; }
  catch (error) { if (i === 60) throw error; await new Promise((done) => setTimeout(done, 1000)); }
}
const page = browser.contexts()[0].pages()[0] ?? (await browser.contexts()[0].waitForEvent('page'));
page.setDefaultTimeout(60000);
const must = (what, fine) => { if (!fine) throw new Error(what); console.log('ok: ' + what); };
const go = (name) => page.getByRole('navigation').getByRole('button', { name, exact: true }).click();
await page.waitForSelector('table.table tbody tr');
must('the list of applications was read', (await page.locator('table.table tbody tr').count()) > 0);
if (step === 'new') {
  await page.locator('table.table tbody tr').first().click();
  await page.locator('aside.panel #detail-title').waitFor();
  console.log('ok: the details of an application opened');
}
await go('Settings');
const updates = page.locator('#automatic-updates');
const dark = page.getByRole('radio', { name: 'Dark', exact: true });
await updates.waitFor();
if (step === 'old') {
  must('automatic updates are on at first', await updates.isChecked());
  await updates.click();
  // The round button itself is hidden: a person clicks its label.
  await page.locator('label.segment', { hasText: 'Dark' }).click();
  await page.waitForTimeout(1500);
}
must('automatic updates are off', !(await updates.isChecked()));
must('the appearance is dark', await dark.isChecked());
await page.getByRole('button', { name: /About SpiderCleaner/ }).first().click();
await page.getByText(version, { exact: false }).first().waitFor();
console.log('ok: About shows ' + version);
await page.screenshot({ path: picture });
await browser.close();
'@ | Set-Content $driver -Encoding utf8

function Open([string]$step, [string]$expected) {
  Start-Process $exe
  node $driver $Playwright $Port $step $expected (Join-Path $pictures "windows-$step.png")
  if ($LASTEXITCODE -ne 0) { Fail "the window of $expected" }
  $handle = @(Running | Where-Object MainWindowHandle -ne 0).Count
  if ((Running).Count -ne 1 -or $handle -ne 1) { Fail "$((Running).Count) processes and $handle windows of the app" }
  if ($step -eq 'new') {
    Start-Process $exe
    Start-Sleep 5
    if ((Running).Count -ne 1) { Fail 'a second start made a second copy' }
    Ok 'a second start makes no second copy'
  }
  Running | Stop-Process -Force
  Start-Sleep 3
}

# The port lets the driver above read the window's page. A hosted runner works elevated, and there WebView2
# takes no notice of the environment variable WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS (seen on 2026-12-31 with
# WebView2 159). It follows this policy of the machine, which names SpiderCleaner alone.
$policy = 'HKLM:\Software\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
New-Item $policy -Force | Out-Null
New-ItemProperty $policy -Name 'spidercleaner.exe' -Value "--remote-debugging-port=$Port" -PropertyType String -Force | Out-Null

$before = Install $Old
Ok "installed $before"
Open 'old' $before
$chosen = Get-Content $settingsFile -Raw
# The web view's own cache comes and goes, and so do the open files of the database.
$files = @(Get-ChildItem $dataDirs -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.FullName -notmatch '\\EBWebView\\|-wal$|-shm$|\.lock$' } | ForEach-Object FullName)
Write-Host "note: the version before made: $($files -join ', ')"
if ($files.Count -lt 2) { Fail 'the version before made no data' }

$now = Install $New
if ($now -ne $Version) { Fail "installed $now, expected $Version" }
Ok "installed $now over $before"
Open 'new' $now
if ((Get-Content $settingsFile -Raw) -cne $chosen) { Fail 'the update changed the settings' }
$lost = @($files | Where-Object { -not (Test-Path $_) })
if ($lost) { Fail "the update took away: $($lost -join ', ')" }
Ok "$now keeps the settings and the data of $before"

Start-Process (Join-Path $dir 'uninstall.exe') -ArgumentList '/S' -Wait
foreach ($i in 1..60) { if (-not (Test-Path $dir)) { break }; Start-Sleep 1 }
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SpiderCleaner.lnk'
$left = @($dir, $key, $shortcut | Where-Object { Test-Path $_ })
# This script also runs by hand on a published version, which may be one from before the correction.
if ((Test-Path $vendorKey) -and [version]($Version -replace '-.*') -gt [version]'0.2.4') { $left += $vendorKey }
if ($left) { Fail "the uninstaller left: $($left -join ', ')" }
Ok 'its own uninstaller removed the program, the entry, the shortcut and the key of the installer'
"RELEASE FILES Windows: passed ($before, then $now over it)"
