#Requires -Version 7.0
# Run after New-BenchmarkBuild.ps1, on an idle Windows desktop.
[CmdletBinding()]
param(
    [ValidateRange(1,50)][int]$Runs = 5,
    [string]$OutputPath = "$PSScriptRoot/../target/startup.csv"
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path "$PSScriptRoot/../target/release/dayward-bench.exe").Path
$hash = (Get-FileHash -LiteralPath $exe).Hash
if (!('DaywardStartup' -as [type])) {
Add-Type -TypeDefinition @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

public static class DaywardStartup {
    [DllImport("user32")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("user32")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    [DllImport("user32")] static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32")] static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("gdi32")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32")] static extern IntPtr CreateDIBSection(IntPtr dc, int[] info, int usage, out IntPtr bits, IntPtr section, int offset);
    [DllImport("gdi32")] static extern IntPtr SelectObject(IntPtr dc, IntPtr obj);
    [DllImport("gdi32")] static extern bool DeleteObject(IntPtr obj);
    [DllImport("gdi32")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32")] static extern bool BitBlt(IntPtr dest,int dx,int dy,int w,int h,IntPtr src,int x,int y,uint op);
    [DllImport("gdi32")] static extern bool GdiFlush();
    struct Rect {public int left,top,width,height;}
    // Three bands: home, widgets, and the title in the content pane.
    static int Count(int[] p,int w,int y0,int y1,int x0,int x1,bool blue,bool dark=false) {
        int n=0;
        for(int y=y0;y<y1;y++) for(int x=x0;x<x1;x++) {
            int c=p[y*w+x], r=(c>>16)&255,g=(c>>8)&255,b=c&255;
            if(blue ? b-r>95 && b>150 && g>50 : dark ? r>160 && g>160 && b>160 : r<110 && g<110 && b<120) n++;
        }
        return n;
    }
    public static double[] Run(Process app) {
        IntPtr context=SetThreadDpiAwarenessContext((IntPtr)(-4));
        IntPtr dc=IntPtr.Zero,mem=IntPtr.Zero,bmp=IntPtr.Zero,old=IntPtr.Zero,h=IntPtr.Zero;
        var clock=Stopwatch.StartNew();
        try {
            if(!app.Start()) throw new Exception("Launch failed");
            double launched=clock.Elapsed.TotalMilliseconds;
            while(clock.ElapsedMilliseconds<5000) {
                app.Refresh();
                if(app.HasExited) throw new Exception("Early exit");
                h=app.MainWindowHandle;
                if(h!=IntPtr.Zero && app.MainWindowTitle=="循日｜Dayward") break;
                h=IntPtr.Zero;
                Thread.Sleep(1);
            }
            double visible=clock.Elapsed.TotalMilliseconds;
            if(h==IntPtr.Zero) throw new Exception("No board");
            GetWindowThreadProcessId(h,out uint pid);
            if(pid!=app.Id || !GetClientRect(h,out Rect rect)) throw new Exception("Unexpected board");
            double scale=GetDpiForWindow(h)/96.0;
            int px(double n) => (int)Math.Round(n*scale);
            if(rect.width<px(1050) || rect.height<px(650)) throw new Exception("Requires the wide sidebar layout");
            double top=Math.Clamp(rect.height/scale*.037,17,40)+62;
            int rail=(int)Math.Clamp(rect.width*.19,px(200),px(240));
            int w=rail+px(190), height=px(top+150);
            var pixels=new int[w*height];
            dc=GetDC(h);
            mem=CreateCompatibleDC(dc);
            bmp=CreateDIBSection(dc,new int[]{40,w,-height,0x200001,0,0,0,0,0,0},0,out IntPtr bits,IntPtr.Zero,0);
            if(dc==IntPtr.Zero || mem==IntPtr.Zero || bmp==IntPtr.Zero) throw new Exception("Capture unavailable");
            old=SelectObject(mem,bmp);
            if(old==IntPtr.Zero || bits==IntPtr.Zero) throw new Exception("Sample buffer unavailable");
            double first=-1,click=-1,reply=-1,prev=-1,gap=0;
            int samples=0,blank=0,after=0,steps=0;
            double lastY=0,lastChange=0,longest=0;
            while(clock.ElapsedMilliseconds<5000) {
                if(!BitBlt(mem,0,0,w,height,dc,0,0,0x00CC0020) || !GdiFlush()) throw new Exception("Cannot sample window");
                Marshal.Copy(bits,pixels,0,pixels.Length);
                double now=clock.Elapsed.TotalMilliseconds;
                if(prev>=0) gap=Math.Max(gap,now-prev);
                prev=now;samples++;
                int home=Count(pixels,w,px(top),px(top+44),px(22),px(135),true);
                int widgets=Count(pixels,w,px(top+98),px(top+143),px(22),px(135),true);
                int title=Count(pixels,w,px(12),px(74),rail,rail+px(185),false);
                int logo=Count(pixels,w,px(18),px(75),px(20),px(160),true);
                // Require contrasting ink and surface in either theme.
                title=Math.Min(title,Count(pixels,w,px(12),px(74),rail,rail+px(185),false,true));
                bool content=logo>300*scale*scale && title>150*scale*scale;
                if(!content) {
                    bool white=true;
                    for(int y=px(8);y<height && white;y+=px(8))
                        for(int x=px(8);x<w;x+=px(8)) {
                            int c=pixels[y*w+x];
                            if((c&255)<230 || ((c>>8)&255)<230 || ((c>>16)&255)<230) { white=false; break; }
                        }
                    if(white) { if(first<0)blank++; else after++; }
                }
                if(content && first<0 && home>100*scale*scale && widgets<10) {
                    first=now;
                    IntPtr point=(IntPtr)((px(top+120)<<16)|px(87));
                    click=clock.Elapsed.TotalMilliseconds;
                    if(!PostMessageW(h,0x200,IntPtr.Zero,point) || !PostMessageW(h,0x201,(IntPtr)1,point) || !PostMessageW(h,0x202,IntPtr.Zero,point))
                        throw new Exception("Click failed");
                } else if(content && first>=0 && reply<0 && widgets>100*scale*scale && home<10) {
                    reply=now;
                }
                // Track the vertical center of the moving sidebar selection, away from text.
                if(first>=0 && content) {
                    int sum=0,n=0;
                    for(int y=px(top); y<px(top+144); y++) {
                        int c=pixels[y*w+px(155)];
                        if((c&255)-((c>>16)&255)>18) {sum+=y; n++;}
                    }
                    if(n>px(20)) {
                        double pos=sum/(n*scale);
                        if(pos>lastY+1) {
                            if(lastY>0) { steps++; longest=Math.Max(longest,now-lastChange); }
                            lastChange=now;lastY=pos;
                        }
                    }
                }
                if(reply>=0 && now>reply+300) {
                    if(lastY<top+113) throw new Exception("Selection did not reach the widgets row");
                    return new double[]{launched,visible,first,reply,reply-click,blank,after,samples,gap,scale,steps,longest,lastChange-click};
                }
                Thread.Sleep(2);
            }
            throw new Exception("Missing home or widgets rendering. First content ms: "+first);
        } finally {
            if(old!=IntPtr.Zero) SelectObject(mem,old);
            if(bmp!=IntPtr.Zero) DeleteObject(bmp);
            if(mem!=IntPtr.Zero) DeleteDC(mem);
            if(dc!=IntPtr.Zero) ReleaseDC(h,dc);
            if(context!=IntPtr.Zero) SetThreadDpiAwarenessContext(context);
        }
    }
}
"@
}
$rows = foreach ($round in 1..$Runs) {
    foreach ($count in 0,3,500) {
        $temp = [IO.Directory]::CreateTempSubdirectory('dayward-startup-bench-')
        $app = [Diagnostics.Process]::new()
        try {
            if ($count) {
                $dir = New-Item -ItemType Directory -Path (Join-Path $temp.FullName Dayward)
                $today = [datetime]::Today
                @{version=1;appearance=0;members=@(foreach($i in 1..$count) {
                    @{id=$i;name="测试订阅 $i";pinned=$false;start=$today.ToString('yyyy-MM-dd');end=$today.AddDays($i).ToString('yyyy-MM-dd')}
                })} | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $dir.FullName members.json) -Encoding utf8NoBOM
            }
            $app.StartInfo.FileName=$exe
            $app.StartInfo.UseShellExecute=$false
            $app.StartInfo.WindowStyle='Hidden'
            $app.StartInfo.Environment['LOCALAPPDATA']=$temp.FullName
            $app.StartInfo.Environment['DAYWARD_BENCH_PROFILE']=$temp.FullName
            $m=[DaywardStartup]::Run($app)
            $app.Refresh()
            if (!$app.CloseMainWindow() -or !$app.WaitForExit(5000) -or $app.ExitCode) { throw 'Unclean exit' }
            [pscustomobject]@{
                Round=$round; Members=$count; ProcessMs=$m[0]; WindowMs=$m[1]; ContentMs=$m[2]
                ResponseMs=$m[3]; ClickMs=$m[4]; InitialWhiteSamples=$m[5]; LaterWhiteSamples=$m[6]
                Samples=$m[7]; MaxSampleGapMs=$m[8]; Scale=$m[9]; Build=$hash
                SelectionSteps=$m[10]; MaxStepGapMs=$m[11]; LastStepMs=$m[12]
            }
        } finally {
            try { if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() } }
            catch [InvalidOperationException] { # Process.Start failed or the child has already exited.
            }
            finally {
                $app.Dispose()
                if ($temp.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and $temp.Name.StartsWith('dayward-startup-bench-')) {
                    Remove-Item -LiteralPath $temp.FullName -Recurse -Force
                }
            }
        }
    }
}
$rows | Export-Csv -NoTypeInformation -LiteralPath $OutputPath
$rows | Format-Table Round,Members,WindowMs,ContentMs,ResponseMs,ClickMs,InitialWhiteSamples,LaterWhiteSamples
