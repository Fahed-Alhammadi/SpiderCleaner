# Builds a tiny Windows Installer package for the real test `tests/real_windows_msi.rs`.
#
# It needs no tool: the database is written with the Windows Installer object that every Windows
# has. The package installs one text file, `spidercleaner-test-dummy.txt`, into INSTALLDIR and
# writes the folder into its uninstall entry. The file lies beside the package, not inside it.
# It installs nothing by itself: the test installs it, for the machine or for the current user.
#
#   pwsh -NoProfile -File dummy-msi.ps1 -Out <folder> -ProductCode '{...}' -Name 'Example MSI Dummy 1'
#
# The name must not hold "SpiderCleaner": SpiderCleaner never offers itself, by name too.

param(
    [Parameter(Mandatory)] [string] $Out,
    [Parameter(Mandatory)] [string] $ProductCode,
    [Parameter(Mandatory)] [string] $Name
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($ProductCode -cnotmatch '^\{[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}\}$') {
    throw 'the product code must be an upper-case GUID in braces'
}
if ($Name -notmatch '^Example [A-Za-z0-9 -]{1,40}$') {
    throw 'the name must start with "Example "'
}

$payload = 'spidercleaner-test-dummy.txt'
$null = New-Item -ItemType Directory -Force $Out
$Out = (Resolve-Path -LiteralPath $Out).Path
$msi = Join-Path $Out 'dummy.msi'
if (Test-Path -LiteralPath $msi) { Remove-Item -LiteralPath $msi }
[System.IO.File]::WriteAllText((Join-Path $Out $payload), "made by a test`n")
$size = (Get-Item -LiteralPath (Join-Path $Out $payload)).Length

$installer = New-Object -ComObject WindowsInstaller.Installer
# 3: create a new database, changes are written on Commit.
$db = $installer.OpenDatabase($msi, 3)

function Invoke-Sql([string] $sql) {
    $view = $db.OpenView($sql)
    $view.Execute()
    $view.Close()
    $null = [System.Runtime.InteropServices.Marshal]::ReleaseComObject($view)
}

Invoke-Sql 'CREATE TABLE `Property` (`Property` CHAR(72) NOT NULL, `Value` LONGCHAR NOT NULL LOCALIZABLE PRIMARY KEY `Property`)'
Invoke-Sql 'CREATE TABLE `Directory` (`Directory` CHAR(72) NOT NULL, `Directory_Parent` CHAR(72), `DefaultDir` CHAR(255) NOT NULL LOCALIZABLE PRIMARY KEY `Directory`)'
Invoke-Sql 'CREATE TABLE `Component` (`Component` CHAR(72) NOT NULL, `ComponentId` CHAR(38), `Directory_` CHAR(72) NOT NULL, `Attributes` SHORT NOT NULL, `Condition` CHAR(255), `KeyPath` CHAR(72) PRIMARY KEY `Component`)'
Invoke-Sql 'CREATE TABLE `Feature` (`Feature` CHAR(38) NOT NULL, `Feature_Parent` CHAR(38), `Title` CHAR(64) LOCALIZABLE, `Description` CHAR(255) LOCALIZABLE, `Display` SHORT, `Level` SHORT NOT NULL, `Directory_` CHAR(72), `Attributes` SHORT NOT NULL PRIMARY KEY `Feature`)'
Invoke-Sql 'CREATE TABLE `FeatureComponents` (`Feature_` CHAR(38) NOT NULL, `Component_` CHAR(72) NOT NULL PRIMARY KEY `Feature_`, `Component_`)'
Invoke-Sql 'CREATE TABLE `File` (`File` CHAR(72) NOT NULL, `Component_` CHAR(72) NOT NULL, `FileName` CHAR(255) NOT NULL LOCALIZABLE, `FileSize` LONG NOT NULL, `Version` CHAR(72), `Language` CHAR(20), `Attributes` SHORT, `Sequence` SHORT NOT NULL PRIMARY KEY `File`)'
Invoke-Sql 'CREATE TABLE `Media` (`DiskId` SHORT NOT NULL, `LastSequence` SHORT NOT NULL, `DiskPrompt` CHAR(64) LOCALIZABLE, `Cabinet` CHAR(255), `VolumeLabel` CHAR(32), `Source` CHAR(72) PRIMARY KEY `DiskId`)'
Invoke-Sql 'CREATE TABLE `CustomAction` (`Action` CHAR(72) NOT NULL, `Type` SHORT NOT NULL, `Source` CHAR(72), `Target` CHAR(255) PRIMARY KEY `Action`)'
Invoke-Sql 'CREATE TABLE `InstallExecuteSequence` (`Action` CHAR(72) NOT NULL, `Condition` CHAR(255), `Sequence` SHORT PRIMARY KEY `Action`)'

# A new upgrade code each time, so two dummies never count as versions of one product.
$upgrade = '{' + [guid]::NewGuid().ToString().ToUpperInvariant() + '}'
$properties = [ordered]@{
    ProductCode     = $ProductCode
    ProductName     = $Name
    ProductVersion  = '1.0.0'
    ProductLanguage = '1033'
    Manufacturer    = 'Example Software'
    UpgradeCode     = $upgrade
}
foreach ($property in $properties.GetEnumerator()) {
    Invoke-Sql ("INSERT INTO ``Property`` (``Property``, ``Value``) VALUES ('{0}', '{1}')" -f $property.Key, $property.Value)
}

# The source of INSTALLDIR is the folder of the package itself (".").
Invoke-Sql "INSERT INTO ``Directory`` (``Directory``, ``Directory_Parent``, ``DefaultDir``) VALUES ('TARGETDIR', '', 'SourceDir')"
Invoke-Sql "INSERT INTO ``Directory`` (``Directory``, ``Directory_Parent``, ``DefaultDir``) VALUES ('INSTALLDIR', 'TARGETDIR', 'EXAMPLE|Example MSI Dummy:.')"
$component = '{' + [guid]::NewGuid().ToString().ToUpperInvariant() + '}'
# 256: a 64-bit component.
Invoke-Sql "INSERT INTO ``Component`` (``Component``, ``ComponentId``, ``Directory_``, ``Attributes``, ``KeyPath``) VALUES ('Main', '$component', 'INSTALLDIR', 256, 'Marker')"
Invoke-Sql "INSERT INTO ``Feature`` (``Feature``, ``Title``, ``Display``, ``Level``, ``Directory_``, ``Attributes``) VALUES ('Complete', 'Everything', 1, 1, 'INSTALLDIR', 0)"
Invoke-Sql "INSERT INTO ``FeatureComponents`` (``Feature_``, ``Component_``) VALUES ('Complete', 'Main')"
# 8192: the file is not inside a cabinet.
Invoke-Sql "INSERT INTO ``File`` (``File``, ``Component_``, ``FileName``, ``FileSize``, ``Attributes``, ``Sequence``) VALUES ('Marker', 'Main', 'SPIDER~1.TXT|$payload', $size, 8192, 1)"
Invoke-Sql "INSERT INTO ``Media`` (``DiskId``, ``LastSequence``) VALUES (1, 1)"
# 51: set a property. The uninstall entry then names the folder, as most products do.
Invoke-Sql "INSERT INTO ``CustomAction`` (``Action``, ``Type``, ``Source``, ``Target``) VALUES ('SetInstallLocation', 51, 'ARPINSTALLLOCATION', '[INSTALLDIR]')"

$sequence = [ordered]@{
    CostInitialize     = 800
    FileCost           = 900
    CostFinalize       = 1000
    SetInstallLocation = 1100
    InstallValidate    = 1400
    InstallInitialize  = 1500
    ProcessComponents  = 1600
    UnpublishFeatures  = 1800
    RemoveFiles        = 3500
    InstallFiles       = 4000
    RegisterUser       = 6000
    RegisterProduct    = 6100
    PublishFeatures    = 6300
    PublishProduct     = 6400
    InstallFinalize    = 6600
}
foreach ($action in $sequence.GetEnumerator()) {
    Invoke-Sql ("INSERT INTO ``InstallExecuteSequence`` (``Action``, ``Sequence``) VALUES ('{0}', {1})" -f $action.Key, $action.Value)
}

# 20: how many values may be changed.
$summary = $db.SummaryInformation(20)
# PowerShell cannot assign to a property with an index of a COM object, so it is set by name.
function Set-Summary([int] $id, $value) {
    $null = $summary.GetType().InvokeMember('Property', 'SetProperty', $null, $summary, @($id, $value))
}
Set-Summary 2 ('Installation Database')
Set-Summary 3 ($Name)
Set-Summary 4 ('Example Software')
Set-Summary 7 ('x64;1033')
Set-Summary 9 ('{' + [guid]::NewGuid().ToString().ToUpperInvariant() + '}')
Set-Summary 14 (200)
# 8: the package says that it needs no administrator rights (what Microsoft documents for this
# bit of "Word Count"). The install for the current user asked for none with it. Whether Windows
# would show its prompt for rights without it was not tried. (2 would mean "the files are
# compressed". Not set: long names, and the file lies beside the package.)
Set-Summary 15 (8)
Set-Summary 18 ('SpiderCleaner real test')
Set-Summary 19 (2)
$summary.Persist()
$db.Commit()

foreach ($object in $summary, $db, $installer) {
    $null = [System.Runtime.InteropServices.Marshal]::ReleaseComObject($object)
}
[GC]::Collect()
[GC]::WaitForPendingFinalizers()
Write-Output $msi
