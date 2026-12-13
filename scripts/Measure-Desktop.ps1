# Run with PowerShell 7 on the Windows desktop. Uses an isolated profile with three fixture memberships.
[CmdletBinding()]
param(
    [string]$Executable = "$PSScriptRoot/../target/release/dayward.exe",
    [ValidateRange(1,3600)][int]$WarmupSeconds = 60,
    [ValidateRange(1,3600)][int]$SampleSeconds = 300,
    [string]$OutputPath
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
if (Get-Process -Name 'dayward*' -ErrorAction SilentlyContinue) {
    throw 'Close other Dayward instances before starting this isolated benchmark.'
}

if (-not ('DaywardBenchmark.Windows' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

namespace DaywardBenchmark {
    public static class Windows {
        private delegate bool WindowCallback(IntPtr window, IntPtr data);
        [DllImport("user32")] private static extern bool EnumWindows(WindowCallback callback, IntPtr data);
        [DllImport("user32")] private static extern bool EnumChildWindows(IntPtr parent, WindowCallback callback, IntPtr data);
        [DllImport("user32", CharSet=CharSet.Unicode)] private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
        [DllImport("user32")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
        [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr window);

        public static bool HasVisibleDesktopCard(int pid) {
            bool found = false;
            EnumWindows((top, _) => {
                IntPtr view = FindWindowEx(top, IntPtr.Zero, "SHELLDLL_DefView", null);
                if (view == IntPtr.Zero) return true;
                EnumChildWindows(view, (child, __) => {
                    GetWindowThreadProcessId(child, out uint owner);
                    found = owner == (uint)pid && IsWindowVisible(child);
                    return !found;
                }, IntPtr.Zero);
                return !found;
            }, IntPtr.Zero);
            return found;
        }
    }
}
"@
}

$profile = Join-Path ([System.IO.Path]::GetTempPath()) ("dayward-bench-" + [guid]::NewGuid().ToString('N'))
$data = Join-Path $profile 'Dayward'
New-Item -ItemType Directory -Path $data | Out-Null

function Wait-For([scriptblock]$Ready, [string]$Failure) {
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        if (& $Ready) { return }
        Start-Sleep -Milliseconds 100
    }
    throw $Failure
}

try {
    $today = [DateTime]::Today
    @{
        version = 1
        appearance = 0
        desktop_enabled = $true
        members = @(foreach ($index in 1..3) {
            @{
                id = $index; name = "性能测试会员 $index"; pinned = $true
                start = $today.ToString('yyyy-MM-dd')
                end = $today.AddDays(9 * $index).ToString('yyyy-MM-dd')
            }
        })
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $data 'members.json') -Encoding utf8NoBOM

    $app = Start-Process -FilePath $exe -Environment @{ LOCALAPPDATA = $profile } -PassThru
    Wait-For { $app.Refresh(); -not $app.HasExited -and $app.MainWindowTitle -like '循日*' } 'The membership board did not open.'
    Wait-For { [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id) } 'The three-card deck did not attach to the desktop.'
    $boardWindow = $app.MainWindowHandle
    if (-not $app.CloseMainWindow()) { throw 'Could not close the board for the desktop-only measurement.' }
    Wait-For {
        $app.Refresh()
        -not $app.HasExited -and -not [DaywardBenchmark.Windows]::IsWindowVisible($boardWindow) -and [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id)
    } 'Expected a visible desktop card with the board closed.'

    Write-Host "Desktop card confirmed, warming up for $WarmupSeconds seconds."
    Start-Sleep -Seconds $WarmupSeconds
    $app.Refresh()
    $cpuStart = $app.TotalProcessorTime.TotalSeconds
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $samples = [System.Collections.Generic.List[long]]::new()
    do {
        $app.Refresh()
        if ($app.HasExited -or -not [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id)) {
            throw 'The desktop card stopped being visible during the benchmark.'
        }
        if ([DaywardBenchmark.Windows]::IsWindowVisible($boardWindow)) {
            throw 'The board reopened during the desktop-only measurement.'
        }
        $samples.Add($app.PrivateMemorySize64)
        $remaining = $SampleSeconds - $clock.Elapsed.TotalSeconds
        if ($remaining -gt 0) { Start-Sleep -Milliseconds ([int](1000 * [Math]::Min(5, $remaining))) }
    } while ($clock.Elapsed.TotalSeconds -lt $SampleSeconds)
    $app.Refresh()
    $samples.Add($app.PrivateMemorySize64)
    $elapsed = $clock.Elapsed.TotalSeconds
    $cpuPercent = 100 * ($app.TotalProcessorTime.TotalSeconds - $cpuStart) / $elapsed / [Environment]::ProcessorCount
    $os = Get-CimInstance Win32_OperatingSystem
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    $memory = $samples | Measure-Object -Average -Maximum
    $result = [ordered]@{
        Time = [DateTimeOffset]::Now.ToString('o')
        Build = (Get-FileHash -LiteralPath $exe).Hash
        OS = $os.Caption
        OSBuild = $os.BuildNumber
        CPU = $cpu.Name
        LogicalProcessors = [Environment]::ProcessorCount
        Renderer = 'Slint software'
        Cards = 3
        WarmupSeconds = $WarmupSeconds
        SampleSeconds = [Math]::Round($elapsed, 2)
        PrivateMemoryAverageMB = [Math]::Round($memory.Average / 1e6, 2)
        PrivateMemoryPeakMB = [Math]::Round($memory.Maximum / 1e6, 2)
        CPUPercentOfMachine = [Math]::Round($cpuPercent, 4)
        MemoryTargetPassed = $memory.Maximum -le 20000000
        CPUTargetPassed = $cpuPercent -le 0.1
    }
    if ($OutputPath) { $result | ConvertTo-Json | Set-Content -LiteralPath $OutputPath -Encoding utf8NoBOM }
    [pscustomobject]$result
}
finally {
    if ($app -and -not $app.HasExited) { Stop-Process -InputObject $app }
    foreach ($file in @('members.json','members.bak')) {
        $candidate = Join-Path $data $file
        if (Test-Path -LiteralPath $candidate) { Remove-Item -LiteralPath $candidate }
    }
    Remove-Item -LiteralPath $data
    Remove-Item -LiteralPath $profile
}
