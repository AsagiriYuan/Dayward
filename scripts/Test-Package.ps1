#Requires -Version 7.0
[CmdletBinding()]
param(
    [string]$Executable = "$PSScriptRoot/../target/release/dayward.exe",
    [string]$OutputDirectory = "$PSScriptRoot/../target/packages",
    [switch]$SmokeTest
)
$ErrorActionPreference = 'Stop'
$meta = cargo metadata --manifest-path "$PSScriptRoot/../Cargo.toml" --locked --format-version 1 --no-deps | ConvertFrom-Json
$version = $meta.packages[0].version
$info = (Get-Item -LiteralPath $Executable).VersionInfo
if (!$version -or $info.ProductVersion -cne $version -or $info.FileVersion -cne $version -or
    $info.IsPreRelease -ne $version.Contains('-')) {
    throw "Binary version mismatch: expected $version, found $($info.ProductVersion)"
}
$name = "Dayward-v$version-windows-x64.zip"
$file = Join-Path $OutputDirectory $name
$digest = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
if ((Get-Content -LiteralPath "$file.sha256" -Raw) -cne "$digest  $name`n") { throw 'Invalid SHA-256 sidecar or line ending' }
$expected = @{
    'dayward.exe' = $Executable
    'LICENSE' = "$PSScriptRoot/../LICENSE"
    '试用说明.txt' = "$PSScriptRoot/../docs/试用说明.txt"
    'THIRD-PARTY-NOTICES.txt' = "$OutputDirectory/THIRD-PARTY-NOTICES.txt"
}
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $file).Path)
try {
    if ($zip.Entries.Count -ne $expected.Count) { throw 'Unexpected package contents' }
    foreach ($key in $expected.Keys) {
        $entry = $zip.GetEntry($key)
        if (!$entry -or !$entry.Length) { throw "Missing or empty $key" }
        $stream = $entry.Open()
        try { $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream)) }
        finally { $stream.Dispose() }
        if ($hash -ne (Get-FileHash -LiteralPath $expected[$key]).Hash) { throw "Invalid $key" }
    }
} finally { $zip.Dispose() }
Write-Host "Verified $name  $digest"

# Interactive only. Exercise the actual ZIP, including a non-ASCII path with spaces.
if (!$SmokeTest) { return }
if (Get-Process -Name dayward -ErrorAction SilentlyContinue) {
    throw 'Close Dayward before running an isolated package smoke test.'
}
$temp = [IO.Directory]::CreateTempSubdirectory('dayward-qa-')
try {
    $folder = Join-Path $temp.FullName '循日 Dayward'
    [IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path $file).Path, $folder)
    foreach ($case in 'empty', 'preview-1', 'format-2') {
        $local = Join-Path $temp.FullName $case
        $data = Join-Path $local 'Dayward'
        $save = Join-Path $data 'members.json'
        New-Item -ItemType Directory -Path $local | Out-Null
        if ($case -ne 'empty') {
            New-Item -ItemType Directory -Path $data | Out-Null
            Copy-Item -LiteralPath "$PSScriptRoot/../tests/fixtures/$case.json" -Destination $save
            $before = (Get-FileHash -LiteralPath $save).Hash
        }
        $app = Start-Process -FilePath (Join-Path $folder 'dayward.exe') -WorkingDirectory $local -WindowStyle Hidden -Environment @{LOCALAPPDATA=$local} -PassThru
        try {
            $clock = [Diagnostics.Stopwatch]::StartNew()
            do {
                Start-Sleep -Milliseconds 100
                $app.Refresh()
                if ($app.HasExited) { throw "$case exited before showing the board" }
                if ($clock.Elapsed.TotalSeconds -gt 10) { throw "$case did not show the board" }
            } until ($app.MainWindowTitle -like '循日*Dayward*')
            Start-Sleep -Milliseconds 500
            if (!$app.Responding -or !$app.CloseMainWindow() -or !$app.WaitForExit(5000) -or $app.ExitCode -ne 0) {
                throw "$case failed to close cleanly"
            }
        } finally {
            if (!$app.HasExited) { Stop-Process -InputObject $app; $app.WaitForExit() }
            $app.Dispose()
        }
        if ($case -ne 'empty' -and (Get-FileHash -LiteralPath $save).Hash -ne $before) {
            throw "$case was rewritten on read"
        }
        Write-Host "Launch, response and clean exit passed for $case"
    }
} finally {
    if ($temp.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and $temp.Name.StartsWith('dayward-qa-')) {
        Remove-Item -LiteralPath $temp.FullName -Recurse -Force
    }
}
