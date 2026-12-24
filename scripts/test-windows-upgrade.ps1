# Upgrades a real TieZ 0.3.3 to the installer that was just built, both ways a
# user can: from inside the app, and by double-clicking the new installer.
# Installs and removes TieZ for the current user, so only run it on CI or in a
# throwaway virtual machine.
param([Parameter(Mandatory)][string]$NewSetup, [Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
$oldSha = 'fd804a88de981a44c45ed25d5bbaae3f80c1ff175d72d59998d3d508aa7db25b'
$oldUrl = 'https://github.com/jimuzhe/tiez-clipboard/releases/download/v0.3.3/TieZ_0.3.3_x64-setup.exe'
if ($env:CI -ne 'true') { throw 'Refusing to run outside CI: this replaces the installed TieZ.' }

$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\TieZ'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$installDir = Join-Path $env:LOCALAPPDATA 'TieZ'
$exe = Join-Path $installDir 'tiez-app.exe'
$database = Join-Path $env:APPDATA 'com.tiez.app\clipboard.db'
$NewSetup = (Resolve-Path $NewSetup).Path

function Assert($condition, $message) {
    if (-not $condition) { throw "FAILED: $message" }
    Write-Host "ok   $message"
}
function Wait-Until($seconds, $message, [scriptblock]$test) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) { if (& $test) { return }; Start-Sleep -Milliseconds 500 }
    throw "FAILED: timed out waiting for: $message"
}
function Installed-Version { (Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue).DisplayVersion }
function Stop-TieZ { Get-Process tiez-app -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1 }

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$ui = [System.Windows.Automation.AutomationElement]
$scope = [System.Windows.Automation.TreeScope]
$controls = [System.Windows.Automation.ControlType]
function Find-All($root, $type) {
    $root.FindAll($scope::Descendants, (New-Object System.Windows.Automation.PropertyCondition($ui::ControlTypeProperty, $type)))
}
function Find-Windows($process) {
    $ui::RootElement.FindAll($scope::Children, (New-Object System.Windows.Automation.PropertyCondition($ui::ProcessIdProperty, $process.Id)))
}
# Never use Start-Process -Wait here: it also waits for everything the installer
# starts, such as TieZ itself, which keeps running.
function Fail-Open($process, $message) {
    foreach ($window in (Find-Windows $process)) {
        Write-Host "     window: $($window.Current.Name)"
        foreach ($item in $window.FindAll($scope::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
            Write-Host "       $($item.Current.ControlType.ProgrammaticName): $($item.Current.Name)"
        }
    }
    throw "FAILED: $message"
}
# Clicks through an installer like a user who accepts every default. Returns
# whether each choice on the "already installed" page was selected.
function Click-Through($path) {
    $selected = $null
    $setup = Start-Process $path -PassThru
    $end = (Get-Date).AddSeconds(90)
    while (-not $setup.HasExited) {
        if ((Get-Date) -gt $end) { Fail-Open $setup 'the installer did not finish' }
        Start-Sleep -Milliseconds 700
        try {
            foreach ($window in (Find-Windows $setup)) {
                $radios = @(Find-All $window $controls::RadioButton)
                if ($radios.Count -eq 2 -and $null -eq $selected) {
                    $selected = @($radios | ForEach-Object {
                        $isSelected = $_.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern).Current.IsSelected
                        Write-Host "     choice: $($_.Current.Name) = $isSelected"
                        $isSelected
                    })
                }
                $next = @(Find-All $window $controls::Button) |
                    Where-Object { $_.Current.IsEnabled -and $_.Current.Name -match '^(OK|Next|Install|Finish)\b' } |
                    Select-Object -First 1
                if ($next) {
                    Write-Host "     click: $($next.Current.Name)"
                    $next.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
                    break
                }
            }
        } catch {
            # The page changed while it was being read; look again.
            Write-Host "     retry: $($_.Exception.Message)"
        }
    }
    , $selected
}

function Install-Old {
    Click-Through $oldSetup | Out-Null
    Assert ((Installed-Version) -eq '0.3.3') '0.3.3 is installed'
    if (-not (Get-Process tiez-app -ErrorAction SilentlyContinue)) { Start-Process $exe }
    Wait-Until 40 'the 0.3.3 database' { Test-Path $database }
    Start-Sleep 4
    Assert ([bool](Get-Process tiez-app -ErrorAction SilentlyContinue)) '0.3.3 is running'
    # What a user may keep next to the program, and "start with Windows".
    New-Item -ItemType Directory -Force (Join-Path $installDir 'my-data') | Out-Null
    Set-Content (Join-Path $installDir 'my-data\keep.txt') 'keep'
    Set-ItemProperty $runKey 'TieZ' "`"$exe`" --minimized"
}
function Assert-Upgraded {
    # The 0.3.3 uninstaller deletes the folder about 3 seconds after it ends.
    Start-Sleep 12
    Assert ((Installed-Version) -eq $Version) "$Version is registered"
    Assert (Test-Path $exe) 'the program is there'
    Assert ((Get-Item $exe).VersionInfo.ProductVersion -like "$Version*") "the program is $Version"
    Assert (Test-Path (Join-Path $installDir 'my-data\keep.txt')) 'files next to the program are kept'
    Assert (Test-Path $database) 'the database is kept'
    Assert ([bool](Get-ItemProperty $runKey).TieZ) 'start with Windows is kept'
}

$oldSetup = Join-Path $env:TEMP 'TieZ_0.3.3_x64-setup.exe'
Invoke-WebRequest $oldUrl -OutFile $oldSetup
Assert ((Get-FileHash $oldSetup -Algorithm SHA256).Hash -eq $oldSha) 'downloaded the published 0.3.3'

Write-Host "`n== Update from inside the app =="
Install-Old
# The arguments the updater in 0.3.3 passes. Nothing may need a click.
$update = Start-Process $NewSetup -ArgumentList '/P', '/R', '/UPDATE', '/ARGS' -PassThru
if (-not $update.WaitForExit(90000)) { Fail-Open $update 'the update did not finish by itself' }
Assert-Upgraded
Assert ([bool](Get-Process tiez-app -ErrorAction SilentlyContinue)) 'the new version started by itself'

Write-Host "`n== Double-click the new installer =="
Stop-TieZ
Start-Process (Join-Path $installDir 'uninstall.exe') -ArgumentList '/S'
Wait-Until 60 'the uninstall to finish' { -not (Test-Path $installDir) }
Start-Sleep 8
Install-Old
$selected = Click-Through $NewSetup
Assert ($null -ne $selected) 'the "already installed" page was shown'
Assert (-not $selected[0] -and $selected[1]) 'installing over the old version is preselected'
Assert-Upgraded
Stop-TieZ
Write-Host "`nBoth ways to upgrade work."
