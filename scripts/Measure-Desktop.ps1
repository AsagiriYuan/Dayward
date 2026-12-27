# Run with PowerShell 7 on the Windows desktop. Uses an isolated profile with three fixture memberships.
[CmdletBinding()]
param(
    [string]$Executable = "$PSScriptRoot/../target/release/dayward.exe",
    [ValidateRange(1,3600)][int]$WarmupSeconds = 60,
    [ValidateRange(1,3600)][int]$SampleSeconds = 300,
    [switch]$BoardOnly,
    [switch]$TrayOnly,
    [switch]$Isolated,
    [switch]$Acrylic,
    [switch]$QuietLogin,
    [string]$OutputPath
)

$ErrorActionPreference = 'Stop'
if ($TrayOnly -and ($BoardOnly -or $Acrylic)) { throw 'TrayOnly has no visible surfaces.' }
if ($TrayOnly) { $QuietLogin = $true }
if ($BoardOnly -and $QuietLogin) { throw 'BoardOnly requires a visible launch.' }
$cards = -not ($BoardOnly -or $TrayOnly)
if ($Isolated) {
    if ($PSBoundParameters.ContainsKey('Executable')) { throw 'Use New-BenchmarkBuild.ps1 for isolated runs.' }
    $Executable = "$PSScriptRoot/../target/release/dayward-bench.exe"
}
$exe = (Resolve-Path -LiteralPath $Executable).Path
if (-not $Isolated -and (Get-Process -Name 'dayward*' -ErrorAction SilentlyContinue)) {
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
        [DllImport("user32")] private static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr w, IntPtr l);
        [DllImport("user32", SetLastError=true)] public static extern uint GetGuiResources(IntPtr process, uint flags);
        public static bool CloseBoard(IntPtr hwnd, int pid) {
            GetWindowThreadProcessId(hwnd, out uint owner);
            return owner == (uint)pid && PostMessageW(hwnd, 0x0010, IntPtr.Zero, IntPtr.Zero);
        }

        [DllImport("user32")] private static extern int GetWindowLongW(IntPtr hwnd, int index);
        [DllImport("user32")] private static extern IntPtr GetForegroundWindow();
        public static bool QuietSession(int pid) {
            GetWindowThreadProcessId(GetForegroundWindow(), out uint foreground);
            if (foreground == (uint)pid) return false;
            bool quiet = true;
            EnumWindows((window, _) => {
                GetWindowThreadProcessId(window, out uint owner);
                // A visible top-level window must be a non-activating, non-topmost popup.
                const int mask = 0x08000000 | 0x00000008; // NOACTIVATE | TOPMOST
                if (owner == (uint)pid && IsWindowVisible(window))
                    quiet = (GetWindowLongW(window, -20) & mask) == 0x08000000;
                return quiet;
            }, IntPtr.Zero);
            return quiet;
        }
        [DllImport("dwmapi")] private static extern int DwmGetWindowAttribute(IntPtr hwnd, int attr, out int value, int size);
        [StructLayout(LayoutKind.Sequential)]
        private struct IconId { public uint size; public IntPtr hwnd; public uint id; public Guid guid; }
        [StructLayout(LayoutKind.Sequential)]
        private struct Rect { public int left, top, right, bottom; }
        [DllImport("shell32")] private static extern int Shell_NotifyIconGetRect(ref IconId id, out Rect bounds);
        private static IntPtr TrayWindow(int pid, bool isolated) {
            string title = isolated ? $"Dayward.Bench.{pid}.Tray" : "Dayward.MemberStore.Tray";
            var hwnd = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "STATIC", title);
            GetWindowThreadProcessId(hwnd, out uint owner);
            return owner == (uint)pid ? hwnd : IntPtr.Zero;
        }
        public static bool RequestExit(int pid, bool isolated) {
            var hwnd = TrayWindow(pid, isolated);
            // WM_COMMAND, same id as Exit in the tray menu.
            return hwnd != IntPtr.Zero && PostMessageW(hwnd, 0x0111, (IntPtr)3, IntPtr.Zero);
        }
        public static bool HasTray(int pid, bool isolated) {
            var hwnd = TrayWindow(pid, isolated);
            var id = new IconId { size = (uint)Marshal.SizeOf<IconId>(), hwnd = hwnd, id = 1 };
            return hwnd != IntPtr.Zero && Shell_NotifyIconGetRect(ref id, out _) >= 0;
        }
        public static bool BoardAcrylic(IntPtr hwnd) {
            return DwmGetWindowAttribute(hwnd, 38, out int backdrop, sizeof(int)) == 0 && backdrop == 3;
        }
        public static bool HasVisibleDesktopCard(int pid, bool acrylic) {
            bool found = false;
            EnumWindows((top, _) => {
                if (acrylic) {
                    // The DWM card is a non-activating popup. Reject fallback child cards.
                    GetWindowThreadProcessId(top, out uint process);
                    found = process == (uint)pid && IsWindowVisible(top)
                        && (GetWindowLongW(top, -20) & 0x08000000) != 0
                        // DWMWA_SYSTEMBACKDROP_TYPE must be DWMSBT_TRANSIENTWINDOW.
                        && DwmGetWindowAttribute(top, 38, out int backdrop, sizeof(int)) == 0 && backdrop == 3;
                    return !found;
                }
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
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    while ($timeout.Elapsed.TotalSeconds -lt 3) {
        if (& $Ready) { return }
        Start-Sleep -Milliseconds 10
    }
    throw $Failure
}

try {
    $today = [DateTime]::Today
    @{
        version = 1
        appearance = 0
        desktop_enabled = $cards
        prefer_acrylic_board = $BoardOnly -and $Acrylic
        prefer_acrylic_desktop = $cards -and $Acrylic
        members = @(foreach ($index in 1..3) {
            @{
                id = $index; name = "性能测试会员 $index"; pinned = $true
                start = $today.ToString('yyyy-MM-dd')
                end = $today.AddDays(9 * $index).ToString('yyyy-MM-dd')
            }
        })
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $data 'members.json') -Encoding utf8NoBOM

    $launch = @{ FilePath = $exe; WindowStyle = 'Hidden'; Environment = @{ LOCALAPPDATA = $profile }; PassThru = $true }
    if ($Isolated) { $launch.Environment.DAYWARD_BENCH_PROFILE = $profile }
    if ($QuietLogin) { $launch.ArgumentList = @('--login', '--quiet') }
    $build = (Get-FileHash -LiteralPath $exe).Hash
    $launchClock = [Diagnostics.Stopwatch]::StartNew()
    $app = Start-Process @launch
    $firstWindowMs = $null
    $boardWindow = [IntPtr]::Zero
    function Test-QuietTarget {
        if ($TrayOnly) { return [DaywardBenchmark.Windows]::HasTray($app.Id, [bool]$Isolated) }
        return [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id, [bool]$Acrylic)
    }
    if ($QuietLogin) {
        # Include startup in the focus check, before the performance warm-up.
        for ($i = 0; $i -lt 60; $i++) {
            if ($app.HasExited -or -not [DaywardBenchmark.Windows]::QuietSession($app.Id)) {
                throw 'Quiet launch exited, took focus or opened an unexpected window.'
            }
            if ($null -eq $firstWindowMs -and (Test-QuietTarget)) {
                $firstWindowMs = $launchClock.ElapsedMilliseconds
            }
            Start-Sleep -Milliseconds 50
        }
        if (-not (Test-QuietTarget)) {
            throw 'Quiet launch did not restore the expected tray or card.'
        }
    } else {
        Wait-For { $app.Refresh(); -not $app.HasExited -and $app.MainWindowTitle -like '循日*' } 'The membership board did not open.'
        $firstWindowMs = $launchClock.ElapsedMilliseconds
        $boardWindow = $app.MainWindowHandle
    }
    if (-not $BoardOnly -and -not $QuietLogin) {
        Wait-For { [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id, [bool]$Acrylic) } 'The deck did not attach.'
        # A card can be visible while winit is still attaching it to the desktop.
        Start-Sleep -Milliseconds 200
        if (-not [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id, [bool]$Acrylic)) {
            throw 'The requested card material did not persist through startup.'
        }
        if (-not [DaywardBenchmark.Windows]::CloseBoard($boardWindow, $app.Id)) { throw 'Could not close the board.' }
        Wait-For {
            $app.Refresh()
            -not $app.HasExited -and -not [DaywardBenchmark.Windows]::IsWindowVisible($boardWindow) -and [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id, [bool]$Acrylic)
        } 'Expected a visible deck with the board closed.'
    }
    $scenario = if ($BoardOnly) { 'Board' } elseif ($Acrylic) { 'Acrylic' } else { 'Desktop' }
    if ($BoardOnly -and $Acrylic) { $scenario = 'BoardAcrylic' }
    if ($TrayOnly) { $scenario = 'Tray' }
    if ($QuietLogin) { $scenario = "Quiet$scenario" }
    Write-Host "$scenario confirmed, warming up for $WarmupSeconds seconds."
    Start-Sleep -Seconds $WarmupSeconds
    $app.Refresh()
    $cpuStart = $app.TotalProcessorTime.TotalSeconds
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    $samples = [System.Collections.Generic.List[object]]::new()
    while ($true) {
        $app.Refresh()
        if ($app.HasExited -or ($BoardOnly -and $app.MainWindowHandle -ne $boardWindow) -or
            [DaywardBenchmark.Windows]::IsWindowVisible($boardWindow) -ne [bool]$BoardOnly -or
            ($QuietLogin -and -not [DaywardBenchmark.Windows]::QuietSession($app.Id)) -or
            ($TrayOnly -and -not (Test-QuietTarget)) -or
            ($BoardOnly -and [DaywardBenchmark.Windows]::BoardAcrylic($boardWindow) -ne [bool]$Acrylic) -or
            [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id, [bool]$Acrylic) -ne $cards -or
            [DaywardBenchmark.Windows]::HasVisibleDesktopCard($app.Id, -not $Acrylic)) {
            throw "Unexpected window state during $scenario measurement."
        }
        $gdi = [DaywardBenchmark.Windows]::GetGuiResources($app.Handle, 0)
        $user = [DaywardBenchmark.Windows]::GetGuiResources($app.Handle, 1)
        if ($gdi -eq 0 -or $user -eq 0) { throw "Cannot read GUI resources for $scenario." }
        $samples.Add([pscustomobject]@{
            Seconds = [Math]::Round($clock.Elapsed.TotalSeconds, 3)
            PrivateBytes = $app.PrivateMemorySize64
            Handles = $app.HandleCount
            GdiObjects = $gdi
            UserObjects = $user
            CPUTimeMs = [Math]::Round(1000 * ($app.TotalProcessorTime.TotalSeconds - $cpuStart), 3)
        })
        $remaining = $SampleSeconds - $clock.Elapsed.TotalSeconds
        if ($remaining -le 0) { break }
        Start-Sleep -Milliseconds ([Math]::Ceiling(1000 * [Math]::Min(5.0, $remaining)))
    }
    $elapsed = $clock.Elapsed.TotalSeconds
    $cpuSeconds = $app.TotalProcessorTime.TotalSeconds - $cpuStart
    $cpuPercent = 100 * $cpuSeconds / $elapsed / [Environment]::ProcessorCount
    $os = Get-CimInstance Win32_OperatingSystem
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    # Weight each observation by the time until the next sample. A partial
    # final interval must not influence the result as much as a full one.
    $byteSeconds = 0.0
    for ($i = 1; $i -lt $samples.Count; $i++) {
        $prior = $samples[$i - 1]
        $byteSeconds += $prior.PrivateBytes * ($samples[$i].Seconds - $prior.Seconds)
    }
    $averageBytes = $byteSeconds / ($samples[-1].Seconds - $samples[0].Seconds)
    $memory = $samples | Measure-Object -Property PrivateBytes -Maximum
    $result = [ordered]@{
        Time = [DateTimeOffset]::Now.ToString('o')
        Build = $build
        OS = $os.Caption
        OSBuild = $os.BuildNumber
        CPU = $cpu.Name
        LogicalProcessors = [Environment]::ProcessorCount
        Renderer = 'Slint software'
        Scenario = $scenario
        FirstWindowMs = $firstWindowMs
        CPUTimeMs = [Math]::Round($cpuSeconds * 1000, 3)
        HandleDelta = $samples[-1].Handles - $samples[0].Handles
        GdiDelta = $samples[-1].GdiObjects - $samples[0].GdiObjects
        UserDelta = $samples[-1].UserObjects - $samples[0].UserObjects
        Isolated = [bool]$Isolated
        Cards = if (-not $cards) { 0 } else { 3 }
        WarmupSeconds = $WarmupSeconds
        SampleSeconds = [Math]::Round($elapsed, 2)
        PrivateMemoryAverageMB = [Math]::Round($averageBytes / 1e6, 2)
        PrivateMemoryPeakMB = [Math]::Round($memory.Maximum / 1e6, 2)
        CPUPercentOfMachine = [Math]::Round($cpuPercent, 4)
        Samples = $samples
        MemoryTargetPassed = if ($cards) { $memory.Maximum -le 20000000 } elseif ($BoardOnly -and -not $Acrylic) { $memory.Maximum -le 60000000 }
        CPUTargetPassed = if ($cards) { $cpuPercent -le 0.1 } elseif ($BoardOnly -and -not $Acrylic) { $cpuPercent -le 0.2 }
    }
    if ($OutputPath) { $result | ConvertTo-Json | Set-Content -LiteralPath $OutputPath -Encoding utf8NoBOM }
    [pscustomobject]$result
}
finally {
    if ($app -and -not $app.HasExited) {
        if (-not [DaywardBenchmark.Windows]::RequestExit($app.Id, [bool]$Isolated) -or -not $app.WaitForExit(2000)) {
            if (-not $app.HasExited) { Stop-Process -InputObject $app }
            $app.WaitForExit()
        }
    }
    foreach ($file in @('members.json','members.bak')) {
        $candidate = Join-Path $data $file
        if (Test-Path -LiteralPath $candidate) { Remove-Item -LiteralPath $candidate }
    }
    Remove-Item -LiteralPath $data
    Remove-Item -LiteralPath $profile
}
