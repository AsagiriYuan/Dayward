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

# Address only the native recovery dialog owned by the process we started.
if (!('DaywardRecoveryDialog' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class DaywardRecoveryDialog {
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint owner);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
    public static bool Answer(IntPtr hwnd, uint pid, bool yes) {
        uint owner;
        GetWindowThreadProcessId(hwnd, out owner);
        if (owner != pid) return false;
        var button = GetDlgItem(hwnd, yes ? 6 : 7);
        return button != IntPtr.Zero && PostMessageW(button, 0x00F5, IntPtr.Zero, IntPtr.Zero);
    }
}
"@
}

function Invoke-DaywardStartup([string]$Local, [string]$Answer) {
    $envs = @{LOCALAPPDATA=$Local}
    if (!$PackageExecutable) { $envs.DAYWARD_BENCH_PROFILE = $Local }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $app = Start-Process -FilePath $exe -WorkingDirectory $Local -WindowStyle Hidden -Environment $envs -PassThru
    try {
        $answered = $false
        while ($clock.Elapsed.TotalSeconds -lt 12) {
            Start-Sleep -Milliseconds 40
            $app.Refresh()
            if ($app.HasExited) {
                if ($answered -and $Answer -eq 'cancel' -and $app.ExitCode -eq 0) { return }
                throw "Unexpected exit ($($app.ExitCode))"
            }
            if ($Answer -and !$answered -and $app.MainWindowTitle -eq '循日｜恢复会员存档') {
                $answered = [DaywardRecoveryDialog]::Answer($app.MainWindowHandle,$app.Id,($Answer -eq 'restore'))
            }
            if ($app.MainWindowTitle -ceq '循日｜Dayward') {
                if ($Answer -and (!$answered -or $Answer -eq 'cancel')) { throw 'Unexpected board during recovery' }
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

$temp = [IO.Directory]::CreateTempSubdirectory('dayward-startup-')
try {
    foreach ($case in 'empty','preview-1','format-2','format-3','corrupt','missing') {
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
        $recovery = $case -in 'corrupt','missing'
        $fixture = if ($recovery) { 'format-3' } else { $case }
        $dest = if ($recovery) { $backup } else { $save }
        $raw = Get-Content -Raw -LiteralPath "$PSScriptRoot/../tests/fixtures/$fixture.json"
        if ($fixture -eq 'format-3') {
            # Do not enable tray residency or send real notifications.
            $raw = $raw.Replace('"enabled": true','"enabled": false')
            if (($raw | ConvertFrom-Json).reminders.enabled) { throw 'Unsafe fixture' }
        }
        if ($fixture -eq 'format-3') { [IO.File]::WriteAllText($dest,$raw) }
        else { Copy-Item -LiteralPath "$PSScriptRoot/../tests/fixtures/$fixture.json" -Destination $dest }
        $before = (Get-FileHash $dest).Hash
        if ($recovery) {
            if ($case -eq 'corrupt') {
                [IO.File]::WriteAllText($save,'{"version":3,"members":[')
                $bad = (Get-FileHash $save).Hash
            }
            Invoke-DaywardStartup $local 'cancel'
            if ((Get-FileHash $backup).Hash -ne $before -or
                ($case -eq 'corrupt' -and (Get-FileHash $save).Hash -ne $bad) -or
                ($case -eq 'missing' -and (Test-Path $save)) -or
                (Get-ChildItem $data -Filter 'members.corrupt-*')) { throw 'Cancel changed data' }
            Invoke-DaywardStartup $local 'restore'
            $archives = @(Get-ChildItem $data -Filter 'members.corrupt-*')
            if ((Get-FileHash $backup).Hash -ne $before -or (Get-FileHash $save).Hash -ne $before -or
                ($case -eq 'corrupt' -and ($archives.Count -ne 1 -or (Get-FileHash $archives[0].FullName).Hash -ne $bad)) -or
                ($case -eq 'missing' -and $archives.Count)) { throw 'Recovery changed original bytes' }
        }
        Invoke-DaywardStartup $local
        if ((Get-FileHash $save).Hash -ne $before) { throw "$case was rewritten on read" }
    }
    Write-Host 'All startup and recovery checks passed'
} finally {
    if ($temp.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and $temp.Name.StartsWith('dayward-startup-')) {
        Remove-Item -LiteralPath $temp.FullName -Recurse -Force
    }
}
