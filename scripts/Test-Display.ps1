#Requires -Version 7.0
[CmdletBinding()]
param(
    [ValidateSet(100, 125, 150, 175, 200)]
    [int[]]$Scale = @(100, 125, 150, 175, 200)
)
$ErrorActionPreference = 'Stop'
$previous = @{}
Push-Location "$PSScriptRoot/.."
try {
    foreach ($key in 'DAYWARD_RUN_GUI_TEST','DAYWARD_STUDIO_TEST','DAYWARD_MAXIMIZE_TEST',
                      'SLINT_SCALE_FACTOR','DAYWARD_FORM_PREVIEW_DIR') {
        $previous[$key] = [Environment]::GetEnvironmentVariable($key)
    }
    # Slint also consumes SLINT_SCALE_FACTOR at compile time. Build once without it.
    [Environment]::SetEnvironmentVariable('SLINT_SCALE_FACTOR', $null)
    $messages = cargo test --release --locked --bin dayward --no-run --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0) { throw 'Studio test build failed' }
    $binary = $messages | ConvertFrom-Json | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'dayward' -and $_.profile.test -and $_.executable
    } | Select-Object -ExpandProperty executable -Last 1
    if (!$binary) { throw 'Studio test binary not found' }
    $env:DAYWARD_RUN_GUI_TEST = '1'
    $env:DAYWARD_STUDIO_TEST = '1'
    $env:DAYWARD_MAXIMIZE_TEST = '1'
    foreach ($percent in $Scale) {
        $env:SLINT_SCALE_FACTOR = ($percent / 100).ToString([cultureinfo]::InvariantCulture)
        $env:DAYWARD_FORM_PREVIEW_DIR = (New-Item -ItemType Directory -Force "target/display/$percent").FullName
        $log = "target/display/$percent.log"
        Write-Host "Studio $percent% -> $log"
        $run = Start-Process -FilePath $binary -WindowStyle Hidden -Wait -PassThru `
            -ArgumentList '--exact native_tests::native_flow --ignored --test-threads=1 --nocapture' `
            -RedirectStandardOutput $log -RedirectStandardError "$log.err"
        Get-Content "$log.err" | Add-Content $log
        if ($run.ExitCode -ne 0 -or !(Select-String -Path $log -SimpleMatch 'test result: ok. 1 passed' -Quiet)) {
            Get-Content $log -Tail 20
            throw "Studio display test failed at $percent%"
        }
    }
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key])
    }
    Pop-Location
}
