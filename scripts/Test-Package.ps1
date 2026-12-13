#Requires -Version 7.0
[CmdletBinding()]
param(
    [string]$Executable = "$PSScriptRoot/../target/release/dayward.exe",
    [string]$OutputDirectory = "$PSScriptRoot/../target/packages"
)
$ErrorActionPreference = 'Stop'
$meta = cargo metadata --manifest-path "$PSScriptRoot/../Cargo.toml" --locked --format-version 1 --no-deps | ConvertFrom-Json
$version = $meta.packages[0].version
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
