# Plays the person in the real test `tests/real_windows_msi.rs`.
#
# SpiderCleaner starts `msiexec.exe /x {product code}` without a quiet switch, so Windows
# Installer asks "Are you sure you want to uninstall this product?". This script waits for that
# question and presses Yes or No, as a person would. It touches only the window of the one
# `msiexec.exe` whose command line names the given product code, in its own desktop session.
#
#   pwsh -NoProfile -File press-msi-button.ps1 -ProductCode '{...}' -Button Yes
#
# Exit code 0: pressed. 2: no such window came up in time (for example: no desktop).

param(
    [Parameter(Mandatory)] [string] $ProductCode,
    [Parameter(Mandatory)] [ValidateSet('Yes', 'No')] [string] $Button,
    [int] $TimeoutSeconds = 60
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($ProductCode -cnotmatch '^\{[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}\}$') {
    throw 'the product code must be an upper-case GUID in braces'
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace SpiderCleanerTest -Name Win -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
'@

# The numbers Windows Installer gives the two buttons of its question. They do not depend on
# the language of Windows, the words on the buttons do.
$wanted = if ($Button -eq 'Yes') { '3001' } else { '3002' }
$session = (Get-Process -Id $PID).SessionId
$automation = [System.Windows.Automation.AutomationElement]
$scope = [System.Windows.Automation.TreeScope]
$deadline = (Get-Date).AddSeconds($TimeoutSeconds)

while ((Get-Date) -lt $deadline) {
    $installers = @(Get-CimInstance Win32_Process -Filter "Name = 'msiexec.exe'" |
            Where-Object { $_.SessionId -eq $session -and $_.CommandLine -and $_.CommandLine.Contains($ProductCode) })
    foreach ($process in $installers) {
        $byProcess = New-Object System.Windows.Automation.PropertyCondition(
            $automation::ProcessIdProperty, [int] $process.ProcessId)
        foreach ($window in $automation::RootElement.FindAll($scope::Children, $byProcess)) {
            # Every part of the window is read and compared here. The parts are plain Windows
            # controls: a fresh PowerShell sees their class and number, and not always that
            # they can be pressed, so the press is the message a mouse click ends in.
            $parts = @($window.FindAll($scope::Children, [System.Windows.Automation.Condition]::TrueCondition))
            $found = $parts | Where-Object {
                $_.Current.AutomationId -eq $wanted -and $_.Current.ClassName -eq 'Button'
            } | Select-Object -First 1
            if ($null -ne $found -and $found.Current.NativeWindowHandle -ne 0) {
                $question = $parts | Where-Object { $_.Current.AutomationId -eq '3000' } | Select-Object -First 1
                $text = if ($null -ne $question) { $question.Current.Name } else { '' }
                $said = "pressed '$($found.Current.Name)' in '$($window.Current.Name)': $text"
                # 0x00F5: BM_CLICK.
                $null = [SpiderCleanerTest.Win]::PostMessage(
                    [IntPtr] $found.Current.NativeWindowHandle, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)
                Write-Output $said
                exit 0
            }
        }
    }
    Start-Sleep -Milliseconds 300
}
Write-Output "no question of Windows Installer for $ProductCode came up in $TimeoutSeconds seconds"
exit 2
