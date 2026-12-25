<#
The update trial for Windows: does an installed SpiderCleaner find a newer version, download it, check its
signature, run the new installer and come back as the new version? The release workflow cannot show that. It
proves that latest.json and the signatures are right, not that the app acts on them. Run it on the Windows test
VM over SSH (PowerShell 7) before the first release and before every release that touches the updater:

  pwsh -File scripts\update-trial-windows.ps1 -Source C:\work\SpiderCleaner\_vm\update-src -Out C:\work\SpiderCleaner\_vm\update-trial

-SkipBuild runs only the second half, with the installers a run with the same -Out has already built.

-Source is a scratch copy of the sources. THE SCRIPT CHANGES IT (the version number of the second build), so
never point it at a working tree.

What it does:
  0. Stops at once, before any build, when another session holds C:\work\_gui.lock. It builds nothing then.
  1. Builds the installer twice: as the version in the sources (OLD) and as the next patch version (NEW). Both
     get a trial configuration (tauri build --config): a public key made for this run only, and a feed address on
     this machine (http://127.0.0.1:<FeedPort>). NEW is signed with the private half, which is then deleted.
  2. Refuses when SpiderCleaner is already installed for this user.
  3. In the signed-in desktop session through the GUI helper, holding C:\work\_gui.lock: installs OLD silently,
     serves the feed, starts the app, opens Settings, waits for "Restart to update", presses it, and waits until
     the entry of the installed program says NEW and the app runs again.
  4. Removes SpiderCleaner with its own uninstaller, its data folders, the feed and the lock.

The trial installers cannot update from GitHub, and a released app cannot update from them: the key and the
address are their own. The app is a release build with the released identifier: its list shows the programs of
the VM, and the trial presses nothing but Settings and the update button.

Never run this on a computer you use.
#>
param(
  [Parameter(Mandatory)] [string]$Source,
  [Parameter(Mandatory)] [string]$Out,
  [int]$Port = 9234,
  [int]$FeedPort = 8787,
  # Only the second half: use the installers and the feed a run with the same -Out has already built.
  [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$gui = 'C:\tools\gui-helper\gui.ps1'
$lock = 'C:\work\_gui.lock'
$id = 'io.spidercleaner.desktop'
$dir = Join-Path $env:LOCALAPPDATA 'SpiderCleaner'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SpiderCleaner'
# The installer's own key (folder and language). The silent uninstaller leaves it behind.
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
function Native([string]$what) { if ($LASTEXITCODE -ne 0) { Fail $what } }
# Says who holds the lock of the one desktop. The file holds the project and session name of its owner.
function LockHeldBy { if (Test-Path $lock) { "$(Get-Content $lock -Raw -ErrorAction SilentlyContinue)".Trim() } }

# ---- 0. the desktop must be free ----
# Asked first, before anything is made or built: the two builds take about a quarter of an hour, and the
# trial cannot use the desktop while another session tests on it. The lock is not taken here, so the
# other sessions keep the desktop during the builds. It is asked again and taken below, before the trial.
$holder = LockHeldBy
if ($null -ne $holder) {
  Fail "another session holds ${lock} ('$holder'). Nothing was built and nothing was changed. Run the trial again when that file is gone. Never remove another session's lock."
}

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$oldDir = Join-Path $Out 'old'; $newDir = Join-Path $Out 'new'; $feed = Join-Path $Out 'feed'

# ---- 1. the two builds ----
if (-not $SkipBuild) {
  foreach ($d in $oldDir, $newDir, $feed) { if (Test-Path $d) { Remove-Item -Recurse -Force $d }; New-Item -ItemType Directory $d | Out-Null }
  $desktop = Join-Path $Source 'desktop'
  $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Source 'target' }
  $keys = Join-Path $env:TEMP ("spidercleaner-update-trial-" + [guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory $keys | Out-Null
  Push-Location $desktop
  try {
    npm ci *> (Join-Path $Out 'build.log'); Native 'npm ci'
    $tauri = Join-Path $desktop 'node_modules\.bin\tauri.cmd'
    # A key for this run only. The private half is removed below, also when a build fails.
    & $tauri signer generate --ci --password '""' --write-keys (Join-Path $keys 'trial.key') *>> (Join-Path $Out 'build.log'); Native 'tauri signer generate'
    $conf = Join-Path $keys 'trial.conf.json'
    @{ plugins = @{ updater = @{
      pubkey = (Get-Content (Join-Path $keys 'trial.key.pub') -Raw).Trim()
      endpoints = @("http://127.0.0.1:$FeedPort/latest.json")
      dangerousInsecureTransportProtocol = $true
    } } } | ConvertTo-Json -Depth 5 | Set-Content $conf -Encoding utf8
    $old = (node ..\scripts\release-version.mjs); Native 'release-version.mjs'
    $parts = $old.Split('-')[0].Split('.')
    $new = "$($parts[0]).$($parts[1]).$([int]$parts[2] + 1)"
    "trial: $old -> $new"

    function Build([string]$into) {
      $bundle = Join-Path $target 'release\bundle\nsis'
      if (Test-Path $bundle) { Remove-Item -Recurse -Force $bundle }
      npm run tauri -- build --ci --bundles nsis --config $conf *>> (Join-Path $Out 'build.log'); Native "tauri build (see $Out\build.log)"
      Copy-Item (Join-Path $bundle '*.exe') $into
    }
    Build $oldDir

    # The same sources as the next patch version: the places a version is written, and the lock file.
    $cargo = Join-Path $Source 'Cargo.toml'
    (Get-Content $cargo -Raw).Replace("version = `"$old`"", "version = `"$new`"") | Set-Content $cargo -NoNewline -Encoding utf8
    node -e "const fs=require('fs');for(const f of ['package.json','package-lock.json']){const j=JSON.parse(fs.readFileSync(f,'utf8'));j.version=process.argv[1];if(j.packages&&j.packages['']){j.packages[''].version=process.argv[1]}fs.writeFileSync(f,JSON.stringify(j,null,2)+'\n')}" $new; Native 'the version in package.json'
    Add-Content (Join-Path $Source 'CHANGELOG.md') "`n## $new (trial)`n`n**A trial version for the update test.** It is never released.`n"
    Push-Location $Source; cargo update --workspace --offline *>> (Join-Path $Out 'build.log'); Native 'cargo update'; Pop-Location
    if ((node ..\scripts\release-version.mjs) -ne $new) { Fail "the sources are not version $new after the change" }
    Build $newDir

    $installer = Get-ChildItem $newDir -Filter '*.exe' | Select-Object -First 1
    & $tauri signer sign --private-key-path (Join-Path $keys 'trial.key') --password '""' --app-version $new $installer.FullName *>> (Join-Path $Out 'build.log'); Native 'tauri signer sign'
    $entry = @{ signature = (Get-Content "$($installer.FullName).sig" -Raw).Trim(); url = "http://127.0.0.1:$FeedPort/$($installer.Name)" }
    @{ version = $new; notes = 'A trial version for the update test.'; pub_date = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
       platforms = @{ 'windows-x86_64' = $entry; 'windows-x86_64-nsis' = $entry } } | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $feed 'latest.json') -Encoding utf8
    Copy-Item $installer.FullName $feed
    Remove-Item "$($installer.FullName).sig"
    Set-Content (Join-Path $oldDir 'VERSION') $old; Set-Content (Join-Path $newDir 'VERSION') $new
  }
  finally {
    Pop-Location
    Remove-Item -Recurse -Force $keys -ErrorAction SilentlyContinue
  }
  Ok "built the trial installers of $old and $new"
}
$old = (Get-Content (Join-Path $oldDir 'VERSION')).Trim()
$new = (Get-Content (Join-Path $newDir 'VERSION')).Trim()
$oldInstaller = (Get-ChildItem $oldDir -Filter '*.exe' | Select-Object -First 1).FullName

# ---- 2. and 3. the trial ----
if ((Test-Path $key) -or (Test-Path $dir)) { Fail 'SpiderCleaner is already installed for this user. Not touching it.' }
foreach ($d in $dataDirs) {
  if (Test-Path $d) {
    if (Get-ChildItem $d -Recurse -Force | Select-Object -First 1) { Fail "$d exists already and is not empty. Not touching it." }
    "note: $d was there before the trial, empty"
  }
}
$holder = LockHeldBy
if ($null -ne $holder) {
  Fail "another session took ${lock} in the meantime ('$holder'). The installers are built: run the trial again with -SkipBuild and the same -Out when that file is gone."
}
# Taken by creating the file, which fails when it exists: two sessions that ask in the same moment cannot
# both get it. The text is remembered, so that only this run's own lock is removed at the end.
$mine = "SpiderCleaner update trial, started $(Get-Date -Format s), process $PID"
try {
  $made = [IO.File]::Open($lock, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read)
  try { $bytes = [Text.Encoding]::UTF8.GetBytes($mine); $made.Write($bytes, 0, $bytes.Length) } finally { $made.Dispose() }
}
catch [IO.IOException] {
  Fail "another session took ${lock} in this moment ('$(LockHeldBy)'). The installers are built: run the trial again with -SkipBuild and the same -Out when that file is gone."
}
$server = $null
try {
  # The feed: a few lines of Node that serve the files of one folder to this machine only, and say what was asked.
  $serve = Join-Path $Out 'feed-server.mjs'
  @"
import { createServer } from 'node:http';
import { createReadStream, existsSync, appendFileSync } from 'node:fs';
import { join, basename } from 'node:path';
const dir = process.argv[2], log = process.argv[3];
createServer((req, res) => {
  const file = join(dir, basename(decodeURIComponent(new URL(req.url, 'http://x').pathname)));
  appendFileSync(log, req.method + ' ' + req.url + '\n');
  if (!existsSync(file)) { res.writeHead(404); res.end(); return; }
  res.writeHead(200);
  createReadStream(file).pipe(res);
}).listen($FeedPort, '127.0.0.1');
"@ | Set-Content $serve -Encoding utf8
  $feedLog = Join-Path $Out 'feed.log'
  Set-Content $feedLog ''
  $server = Start-Process node -ArgumentList "`"$serve`"", "`"$feed`"", "`"$feedLog`"" -PassThru -WindowStyle Hidden

  Gui "Start-Process -FilePath '$oldInstaller' -ArgumentList '/S' -Wait" 300 | Out-Null
  $exe = Join-Path $dir 'spidercleaner.exe'
  if (-not (Test-Path $exe)) { Fail "$exe is missing after the install" }
  $installed = (Get-ItemProperty $key).DisplayVersion
  if ($installed -ne $old) { Fail "the installed version is $installed, expected $old" }
  Ok "installed the trial build of $old into $dir"

  # The process id of the old app. The GUI helper prints its result to the host, so nothing of it can be read
  # here: the processes are asked instead, by the path of the installed program. This session sees them.
  function AppProcesses { @(Get-Process -Name spidercleaner -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) }
  if ((AppProcesses).Count -ne 0) { Fail "a process of $exe runs before the trial started the app" }
  Gui "Start-GuiApp -Path '$exe' -WebViewDebugPort $Port" 60 | Out-Null
  $appPid = 0
  foreach ($i in 1..30) {
    $found = AppProcesses
    if ($found.Count -eq 1) { $appPid = [int]$found[0].Id; break }
    if ($found.Count -gt 1) { Fail "more than one process of $exe runs after the start: $(($found.Id) -join ', ')" }
    Start-Sleep 1
  }
  if ($appPid -le 0) { Fail "the process id of the started app could not be read (no process of $exe after 30 seconds). Without it the trial cannot tell the old app from the new one." }
  "note: the old app runs as process $appPid"
  $shot = Join-Path $Out 'update-windows-1-ready.png'
  $script = Join-Path $Out 'drive.mjs'
  @"
import { attach, pageOf } from 'file:///C:/tools/playwright/webview.mjs';
const browser = await attach($Port, { timeout: 60000 });
const page = await pageOf(browser);
await page.waitForSelector('h1', { timeout: 30000 });
await page.getByRole('button', { name: 'Settings', exact: true }).or(page.getByRole('link', { name: 'Settings', exact: true })).first().click();
// The app checks 30 seconds after its start and downloads in the background.
// The button shows in the sidebar and on the Settings screen: either one will do.
const restart = page.getByRole('button', { name: /Restart to update/ }).first();
await restart.waitFor({ timeout: 240000 });
await page.screenshot({ path: String.raw``$shot`` });
console.log(JSON.stringify({ text: (await page.locator('main').innerText()).slice(0, 600) }));
// The app ends itself for the installer: the click may never get its answer.
await restart.click({ noWaitAfter: true, timeout: 10000 }).catch(() => {});
await browser.close().catch(() => {});
"@ | Set-Content $script -Encoding utf8
  $json = node $script
  if ($LASTEXITCODE -ne 0) { Get-Content $feedLog; Fail 'the window never offered "Restart to update"' }
  "note: Settings said: $(($json | Select-Object -Last 1 | ConvertFrom-Json).text -replace '\s+', ' ')"
  Ok '"Restart to update" was offered and pressed'

  $updated = $false
  foreach ($i in 1..180) {
    $now = (Get-ItemProperty $key -ErrorAction SilentlyContinue).DisplayVersion
    # A process that is not the old one, and the old one gone: the app that runs is the one the update started.
    $all = AppProcesses
    $oldRuns = [bool]($all | Where-Object { $_.Id -eq $appPid })
    $running = @($all | Where-Object { $_.Id -ne $appPid })
    if ($now -eq $new -and $running.Count -gt 0 -and -not $oldRuns) { $updated = $true; break }
    Start-Sleep 1
  }
  "note: the feed was asked for: $((Get-Content $feedLog | Where-Object { $_ }) -join ', ')"
  if (-not $updated) { Fail "after the update the entry says '$now', the old process $appPid is $(if ($oldRuns) { 'still running' } else { 'gone' }) and a new process is $(if ($running.Count -gt 0) { 'running' } else { 'not running' }), expected $new, the old one gone and a new one running" }
  $newPid = [int]$running[0].Id
  "note: process ids: old $appPid, new $newPid"
  $fileVersion = (Get-Item $exe).VersionInfo.ProductVersion
  Ok "$old updated itself to $new through `"Restart to update`" and started again (program file says $fileVersion)"
  Gui "Save-GuiShot -Screen -Path '$(Join-Path $Out 'update-windows-2-after.png')'" 60 | Out-Null
  'Update trial passed: NSIS installer, ' + $old + ' to ' + $new
}
finally {
  try {
    if ($server) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    Get-Process -Name spidercleaner -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" } | Stop-Process -Force
    Start-Sleep 2
    if (Test-Path (Join-Path $dir 'uninstall.exe')) {
      & $gui -Command "Start-Process -FilePath '$(Join-Path $dir 'uninstall.exe')' -ArgumentList '/S' -Wait" -Timeout 120 | Out-Null
      foreach ($i in 1..60) { if (-not (Test-Path $dir)) { break }; Start-Sleep 1 }
    }
    foreach ($d in $dataDirs) { if (Test-Path $d) { Remove-Item -Recurse -Force $d } }
    if ((Test-Path $vendorKey) -and -not (Test-Path $dir)) { Remove-Item -Recurse -Force $vendorKey; "note: removed $vendorKey, which the uninstaller left" }
    $left = @()
    if (Test-Path $vendorKey) { $left += $vendorKey }
    if (Test-Path $dir) { $left += $dir }
    if (Test-Path $key) { $left += $key }
    $left += $shortcuts | Where-Object { Test-Path $_ }
    if ($left) { "note: still there after the uninstall: $($left -join ', ')" } else { 'ok: nothing of SpiderCleaner is left on this machine' }
  }
  finally {
    # Only the lock this run made. A lock with another text belongs to another session and stays.
    if ((LockHeldBy) -ceq $mine) { Remove-Item $lock -Force -ErrorAction SilentlyContinue }
    else { "note: ${lock} is not this run's lock any more. Left as it is." }
  }
}
