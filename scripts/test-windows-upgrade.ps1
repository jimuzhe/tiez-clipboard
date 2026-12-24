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

# Plain Win32 calls: UI Automation reports the buttons of these installers as
# unnamed panes on the CI machines.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public class SetupControl {
    public IntPtr Handle; public string Class; public string Text; public int Kind;
}
public static class SetupUi {
    delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr window);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] static extern int GetWindowLong(IntPtr window, int index);
    [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW", CharSet = CharSet.Unicode)]
    static extern IntPtr ReadText(IntPtr window, uint message, IntPtr size, StringBuilder text, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW")]
    static extern IntPtr Ask(IntPtr window, uint message, IntPtr w, IntPtr l, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", EntryPoint = "PostMessageW")] static extern bool Post(IntPtr window, uint message, IntPtr w, IntPtr l);

    public static string Text(IntPtr window) {
        StringBuilder text = new StringBuilder(512); IntPtr result;
        ReadText(window, 0x000D, new IntPtr(512), text, 2, 2000, out result); // WM_GETTEXT
        return text.ToString();
    }
    // A window behind a message box is disabled, so it is left out.
    public static IntPtr[] Windows(int processId) {
        List<IntPtr> found = new List<IntPtr>();
        EnumWindows(delegate(IntPtr window, IntPtr data) {
            uint owner; GetWindowThreadProcessId(window, out owner);
            if (owner == processId && IsWindowVisible(window) && IsWindowEnabled(window)) found.Add(window);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }
    public static SetupControl[] Controls(IntPtr window) {
        List<SetupControl> found = new List<SetupControl>();
        EnumChildWindows(window, delegate(IntPtr child, IntPtr data) {
            if (!IsWindowVisible(child)) return true;
            StringBuilder name = new StringBuilder(64); GetClassName(child, name, 64);
            SetupControl control = new SetupControl();
            control.Handle = child; control.Class = name.ToString(); control.Text = Text(child);
            control.Kind = GetWindowLong(child, -16) & 0xF; // button type
            found.Add(control);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }
    public static bool Enabled(IntPtr window) { return IsWindowEnabled(window); }
    public static bool Checked(IntPtr button) {
        IntPtr result; Ask(button, 0x00F0, IntPtr.Zero, IntPtr.Zero, 2, 2000, out result); // BM_GETCHECK
        return result == new IntPtr(1);
    }
    // What the dialog receives when the button is clicked; works without focus.
    public static void Click(IntPtr button) {
        Post(GetParent(button), 0x0111, new IntPtr(GetDlgCtrlID(button) & 0xFFFF), button); // WM_COMMAND
    }
}
'@
# Never use Start-Process -Wait here: it also waits for everything the installer
# starts, such as TieZ itself, which keeps running.
function Fail-Open($process, $message) {
    foreach ($window in [SetupUi]::Windows($process.Id)) {
        Write-Host "     window: $([SetupUi]::Text($window))"
        foreach ($item in [SetupUi]::Controls($window)) { Write-Host "       $($item.Class): $($item.Text)" }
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
        foreach ($window in [SetupUi]::Windows($setup.Id)) {
            $buttons = @([SetupUi]::Controls($window) | Where-Object { $_.Class -eq 'Button' })
            # 4 and 9 are the two kinds of radio button.
            $radios = @($buttons | Where-Object { $_.Kind -eq 4 -or $_.Kind -eq 9 })
            if ($radios.Count -eq 2 -and $null -eq $selected) {
                $selected = @($radios | ForEach-Object { [SetupUi]::Checked($_.Handle) })
                0..1 | ForEach-Object { Write-Host "     choice: $($radios[$_].Text) = $($selected[$_])" }
            }
            $next = $buttons |
                Where-Object { $_.Kind -le 1 -and [SetupUi]::Enabled($_.Handle) -and ($_.Text -replace '&') -match '^(OK|Next|Install|Finish)\b' } |
                Select-Object -First 1
            if ($next) {
                Write-Host "     click: $($next.Text)"
                [SetupUi]::Click($next.Handle)
                break
            }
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
# The folder itself stays, because the uninstaller keeps files it did not install.
Wait-Until 60 'the uninstall to finish' { -not (Test-Path $exe) -and -not (Test-Path $uninstallKey) }
Start-Sleep 8
Remove-Item -Recurse -Force $installDir, (Split-Path $database) -ErrorAction SilentlyContinue
Install-Old
$selected = Click-Through $NewSetup
Assert ($null -ne $selected) 'the "already installed" page was shown'
Assert (-not $selected[0] -and $selected[1]) 'installing over the old version is preselected'
Assert-Upgraded
Stop-TieZ
Write-Host "`nBoth ways to upgrade work."
