#Requires -Version 7.0
[CmdletBinding()]
param([string]$PackageExecutable)
$ErrorActionPreference = 'Stop'
if ($PackageExecutable) {
    if (Get-Process dayward -ErrorAction SilentlyContinue) { throw 'Exit Dayward before testing the package.' }
    $exe = (Resolve-Path -LiteralPath $PackageExecutable).Path
    Write-Host 'Testing extracted package'
} else {
    $exe = (Resolve-Path -LiteralPath "$PSScriptRoot/../target/release/dayward-bench.exe").Path
    Write-Host 'Testing isolated benchmark build only (not the ZIP)'
}

# Address only the native startup dialog owned by the process we started.
if (!('DaywardStartupDialog' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class DaywardStartupDialog {
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint owner);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window, System.Text.StringBuilder text, int size);
    public static bool HasError(IntPtr hwnd, string expected) {
        var text = new System.Text.StringBuilder(2048);
        var label = IntPtr.Zero;
        while ((label = FindWindowExW(hwnd, label, "Static", null)) != IntPtr.Zero) {
            if (GetWindowTextW(label, text, text.Capacity) > 0 && text.ToString().Contains(expected)) return true;
        }
        return false;
    }
    public static bool Answer(IntPtr hwnd, uint pid, int buttonId) {
        uint owner;
        GetWindowThreadProcessId(hwnd, out owner);
        if (owner != pid) return false;
        var button = GetDlgItem(hwnd, buttonId);
        return button != IntPtr.Zero && PostMessageW(button, 0x00F5, IntPtr.Zero, IntPtr.Zero);
    }
}
"@
}

function Invoke-DaywardStartup([string]$Local, [string]$Answer, [string]$ExpectedError) {
    $envs = @{LOCALAPPDATA=$Local}
    if (!$PackageExecutable) { $envs.DAYWARD_BENCH_PROFILE = $Local }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $options = @{}
    if ($Answer -eq 'quiet') { $options.ArgumentList = @('--login','--quiet') }
    $app = Start-Process @options -FilePath $exe -WorkingDirectory $Local -WindowStyle Hidden -Environment $envs -PassThru
    try {
        $answered = $false
        while ($clock.Elapsed.TotalSeconds -lt 12) {
            Start-Sleep -Milliseconds 40
            $app.Refresh()
            if ($app.HasExited) {
                if ($app.ExitCode -eq 0 -and ($Answer -eq 'quiet' -or
                    ($answered -and $Answer -in 'cancel','error'))) { return }
                throw "Unexpected exit ($($app.ExitCode))"
            }
            if ($Answer -eq 'quiet' -and $app.MainWindowHandle -ne [IntPtr]::Zero) {
                throw "Quiet startup showed a window: $($app.MainWindowTitle)"
            }
            if (!$answered -and $Answer -in 'cancel','restore' -and $app.MainWindowTitle -eq '循日｜恢复会员存档') {
                $button = if ($Answer -eq 'restore') { 6 } else { 7 }
                $answered = [DaywardStartupDialog]::Answer($app.MainWindowHandle,$app.Id,$button)
            }
            if (!$answered -and $Answer -eq 'error' -and $app.MainWindowTitle -ceq '循日 Dayward') {
                if ([DaywardStartupDialog]::HasError($app.MainWindowHandle,$ExpectedError)) {
                    $answered = $app.CloseMainWindow()
                }
            }
            if ($app.MainWindowTitle -ceq '循日｜Dayward') {
                if ($Answer -and (!$answered -or $Answer -ne 'restore')) { throw 'Unexpected board during recovery' }
                Start-Sleep -Milliseconds 500
                if (!$app.Responding -or !$app.CloseMainWindow() -or !$app.WaitForExit(5000) -or $app.ExitCode -ne 0) {
                    throw 'Board failed to respond or exit cleanly'
                }
                return
            }
        }
        throw "Timed out at $($app.MainWindowTitle)"
    } finally {
        if (!$app.HasExited) { Stop-Process -InputObject $app; $app.WaitForExit() }
        $app.Dispose()
    }
}

function Get-ProfileSnapshot([string]$Folder) {
    return (Get-ChildItem -LiteralPath $Folder -File -Force | Sort-Object Name | ForEach-Object {
        $_.Name + '=' + (Get-FileHash -LiteralPath $_.FullName).Hash
    }) -join "`n"
}

$temp = [IO.Directory]::CreateTempSubdirectory('dayward-startup-')
try {
    $errors = @{
        'unsupported' = '存档版本 999 不受支持'
        'both-damaged' = '没有可恢复的备份'
        'no-backup' = '主存档无法读取，且没有备份'
        'only-bad-backup' = '没有可恢复的备份'
    }
    $recoverable = 'corrupt','missing','duplicate-id'
    $normal = 'empty','preview-1','format-2','format-3','valid-with-bad-backup'
    foreach ($case in ($normal + $recoverable + @($errors.Keys | Sort-Object))) {
        Write-Host "Checking $case"
        $local = Join-Path $temp.FullName "循日 测试 $case"
        $data = Join-Path $local 'Dayward'
        $save = Join-Path $data 'members.json'
        $backup = Join-Path $data 'members.bak'
        New-Item -ItemType Directory -Path $local | Out-Null
        if ($case -eq 'empty') {
            Invoke-DaywardStartup $local
            continue
        }
        New-Item -ItemType Directory -Path $data | Out-Null
        $recovery = $case -in $recoverable -or $errors.ContainsKey($case)
        $fixture = if ($recovery -or $case -eq 'valid-with-bad-backup') { 'format-3' } else { $case }
        $dest = if ($recovery) { $backup } else { $save }
        $raw = Get-Content -Raw -LiteralPath "$PSScriptRoot/../tests/fixtures/$fixture.json"
        if ($fixture -eq 'format-3') {
            # Do not enable tray residency or send real notifications.
            $raw = $raw.Replace('"enabled": true','"enabled": false')
            if (($raw | ConvertFrom-Json).reminders.enabled) { throw 'Unsafe fixture' }
        }
        if ($fixture -ne 'format-3') {
            Copy-Item -LiteralPath "$PSScriptRoot/../tests/fixtures/$fixture.json" -Destination $dest
        } elseif ($case -ne 'no-backup') {
            [IO.File]::WriteAllText($dest,$raw)
        }
        if ($case -in 'both-damaged','only-bad-backup','valid-with-bad-backup') {
            [IO.File]::WriteAllText($backup,'{"version":')
        }
        if ($recovery) {
            $blocked = $errors.ContainsKey($case)
            if (!$blocked) { $before = (Get-FileHash $backup).Hash }
            $hasPrimary = $case -notin 'missing','only-bad-backup'
            if ($case -eq 'unsupported') {
                [IO.File]::WriteAllText($save,'{"version":999,"members":[]}')
            } elseif ($case -eq 'duplicate-id') {
                $profile = $raw | ConvertFrom-Json
                $copy = $profile.members[0].PSObject.Copy()
                $copy.uid = [guid]::NewGuid().ToString()
                # Only the numeric member id should conflict, not payment ids.
                $copy.PSObject.Properties.Remove('payments')
                $profile.members += $copy
                [IO.File]::WriteAllText($save,($profile | ConvertTo-Json -Depth 32))
            } elseif ($hasPrimary) {
                [IO.File]::WriteAllText($save,'{"version":3,"members":[')
            }
            $manual = if ($blocked) { 'error' } else { 'cancel' }
            $expectedError = $errors[$case]
            $baseline = Get-ProfileSnapshot $data
            foreach ($answer in 'quiet',$manual) {
                Invoke-DaywardStartup $local $answer $expectedError
                if ((Get-ProfileSnapshot $data) -cne $baseline) {
                    throw "$case changed files during $answer"
                }
            }
            if ($blocked) { continue }
            if ($hasPrimary) { $bad = (Get-FileHash $save).Hash }
            Invoke-DaywardStartup $local 'restore'
            $archives = @(Get-ChildItem $data -Filter 'members.corrupt-*')
            if ((Get-FileHash $backup).Hash -ne $before -or (Get-FileHash $save).Hash -ne $before -or
                ($hasPrimary -and ($archives.Count -ne 1 -or (Get-FileHash $archives[0].FullName).Hash -ne $bad)) -or
                (!$hasPrimary -and $archives.Count)) { throw 'Recovery changed original bytes' }
        }
        $snapshot = Get-ProfileSnapshot $data
        Invoke-DaywardStartup $local
        if ((Get-ProfileSnapshot $data) -cne $snapshot) { throw "$case was rewritten on read" }
    }
    Write-Host 'All startup and recovery checks passed'
} finally {
    if ($temp.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and $temp.Name.StartsWith('dayward-startup-')) {
        Remove-Item -LiteralPath $temp.FullName -Recurse -Force
    }
}
