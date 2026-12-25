<#
The second-volume tests on Windows: is a move to, from or with another volume refused, and does a delete stop
at it? A test cannot make a second volume by itself. This script makes one that is easy to take away again: a
virtual disk in a file. It attaches the file, formats its one volume, mounts that volume in two folders of a
test folder, runs the tests that wait for exactly that, and then detaches the disk and deletes the file. No
existing disk or partition is touched.

Run it on the Windows test VM in a session with administrator rights (an SSH session there has them):

  pwsh -File scripts\second-volume-windows.ps1 -Work C:\work\SpiderCleaner\_vm\second-volume

-Work must not exist. It holds the disk file and the test folder, and it is removed at the end, also when a
test fails. -Source is the copy of the sources to test (default: the folder this script lies in).

What the tests get:
  SPIDERCLEANER_TEST_SECOND_VOLUME  a folder on the new volume (the rename by handle, crates/winsys)
  SPIDERCLEANER_TEST_SPLIT_ROOT     <Work>\split: on the first volume, with the new volume mounted in
                                    other\ and in priv\items\mnt\ (crates/winsys, crates/fsops, crates/recovery)

The tests are debug tests in temporary folders and in -Work. They touch nothing else.

Never run this on a computer you use.
#>
param(
  [Parameter(Mandatory)] [string]$Work,
  [string]$Source = (Split-Path -Parent $PSScriptRoot),
  [int]$SizeMB = 64
)
$ErrorActionPreference = 'Stop'
function Fail($text) { throw "FAILED: $text" }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
  [Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { Fail 'attaching a virtual disk needs administrator rights' }
if (Test-Path $Work) { Fail "$Work exists already. Name a folder that does not." }
New-Item -ItemType Directory $Work | Out-Null
$Work = (Resolve-Path $Work).Path
$disk = Join-Path $Work 'spidercleaner-second-volume.vhdx'
$split = Join-Path $Work 'split'
$mounts = @((Join-Path $split 'other'), (Join-Path $split 'priv\items\mnt'))
$used = (Get-PSDrive -PSProvider FileSystem).Name
$letter = 'Z', 'Y', 'X', 'W', 'V', 'U', 'T', 'S', 'R' | Where-Object { $_ -notin $used } | Select-Object -First 1
if (-not $letter) { Fail 'no free drive letter' }

function Invoke-Diskpart([string[]]$lines, [string]$what) {
  $script = Join-Path $Work 'diskpart.txt'
  $lines | Set-Content $script -Encoding ascii
  $said = diskpart.exe /s $script
  if ($LASTEXITCODE -ne 0) { $said | Write-Host; Fail "diskpart: $what" }
}

$attached = $false
$failed = $null
try {
  Invoke-Diskpart @(
    "create vdisk file=`"$disk`" maximum=$SizeMB type=expandable",
    'attach vdisk',
    'convert mbr',
    'create partition primary',
    'format fs=ntfs quick label=SCTEST',
    "assign letter=$letter"
  ) 'create and attach the virtual disk'
  $attached = $true
  $volume = (Get-Volume -DriveLetter $letter).UniqueId
  "ok: a volume of $SizeMB MB is attached as ${letter}: ($volume)"

  New-Item -ItemType Directory -Force $mounts | Out-Null
  foreach ($mount in $mounts) {
    mountvol $mount $volume
    if ($LASTEXITCODE -ne 0) { Fail "mountvol $mount" }
  }
  $second = "${letter}:\second"
  New-Item -ItemType Directory $second | Out-Null
  "ok: the volume is mounted in $($mounts -join ' and ')"

  $env:SPIDERCLEANER_TEST_SECOND_VOLUME = $second
  $env:SPIDERCLEANER_TEST_SPLIT_ROOT = $split
  Push-Location $Source
  try {
    $log = cargo test --locked --no-fail-fast -p spidercleaner-winsys -p spidercleaner-fsops -p spidercleaner-recovery `
      -- another_volume mounted_folder --nocapture 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
  } finally { Pop-Location }
  $log | Where-Object { $_ -match '^test |^test result|test ran$|panicked|FAILED' } | Write-Host
  if ($code -ne 0) { $log | Select-Object -Last 60 | Write-Host; Fail 'a second-volume test failed' }
  # A test that found no variable passes without doing anything. Each must say that it ran.
  foreach ($line in 'the second-volume test ran', 'the mounted-folder test ran') {
    if (-not ($log -contains $line)) { Fail "missing: $line" }
  }
  $crossed = @($log | Where-Object { $_ -eq 'the cross-volume test ran' }).Count
  if ($crossed -ne 2) { Fail "the cross-volume test ran $crossed times, not 2 (fsops and recovery)" }
  'ok: the rename to another volume, the mounted folder, the move and the delete were refused as written'
} catch {
  $failed = $_
} finally {
  Remove-Item Env:SPIDERCLEANER_TEST_SECOND_VOLUME, Env:SPIDERCLEANER_TEST_SPLIT_ROOT -ErrorAction SilentlyContinue
  if ($attached) {
    # The mounted folders first: a folder that is still a mount is not removed with its content.
    foreach ($mount in $mounts) { if (Test-Path $mount) { mountvol $mount /D | Out-Null } }
    $script = Join-Path $Work 'diskpart.txt'
    @("select vdisk file=`"$disk`"", 'detach vdisk') | Set-Content $script -Encoding ascii
    diskpart.exe /s $script | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Host "NOT DETACHED: $disk. Detach it by hand (diskpart: select vdisk, detach vdisk)." }
  }
  if (-not (Get-Disk | Where-Object Location -eq $disk)) {
    Remove-Item -Recurse -Force $Work -ErrorAction SilentlyContinue
  }
  if (Test-Path $Work) { Write-Host "NOT REMOVED: $Work" } else { "ok: the virtual disk is detached and $Work is gone" }
}
if ($failed) { throw $failed }
'SECOND VOLUME TESTS PASSED'
