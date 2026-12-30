#Requires -Version 7.4
# Run on an interactive Windows desktop. Passive never activates the board.
[CmdletBinding()]
param(
    [ValidateSet('Passive','Borderless')]
    [string]$Mode = 'Passive',
    [ValidateRange(1,10)]
    [int]$Repeat = 1
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$logs = New-Item -ItemType Directory -Force (Join-Path $root "target/occlusion/$stamp-$Mode")
Write-Host "Logs: $($logs.FullName)"
$envs = @{ DAYWARD_RUN_GUI_TEST = '1' }
# Do not accidentally select another native_flow scenario or send notifications.
foreach ($item in Get-ChildItem Env:DAYWARD_*) {
    if ($item.Name -ne 'DAYWARD_RUN_GUI_TEST') { $envs[$item.Name] = $null }
}
if ($Mode -eq 'Borderless') {
    $envs.DAYWARD_RUN_OCCLUSION_TEST = '1'
} else {
    $envs.DAYWARD_RUN_PASSIVE_TEST = '1'
}
foreach ($n in 1..$Repeat) {
    $log = Join-Path $logs.FullName "$Mode-$n.log"
    $run = Start-Process cargo -WorkingDirectory $root -WindowStyle Hidden -Environment $envs -Wait -PassThru `
        -ArgumentList 'test --locked --release native_tests::native_flow -- --exact --ignored --test-threads=1 --nocapture' `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    Get-Content -LiteralPath "$log.err" | Add-Content -LiteralPath $log
    $summary = Select-String -LiteralPath $log -SimpleMatch 'focus and occlusion:'
    if ($run.ExitCode -ne 0 -or !$summary) {
        Get-Content -LiteralPath $log -Tail 20
        if ($Mode -eq 'Borderless' -and (Select-String -LiteralPath $log -Quiet -SimpleMatch 'No foreground baseline before card changes; deck foreground=false')) {
            throw "Borderless trial $n inconclusive. Test window did not establish foreground before sampling. See $log"
        }
        throw "$Mode trial $n failed. See $log"
    }
    Write-Host "Trial $n - $($summary.Line)"
}
