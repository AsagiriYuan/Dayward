[CmdletBinding()]
param(
    [string]$Executable = "$PSScriptRoot/../target/release/dayward.exe",
    [string]$OutputDirectory = "$PSScriptRoot/../target/packages"
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
$guide = (Resolve-Path -LiteralPath "$PSScriptRoot/../docs/试用说明.txt").Path
$manifest = Get-Content -Raw -LiteralPath "$PSScriptRoot/../Cargo.toml"
$version = [regex]::Match($manifest, '(?m)^version\s*=\s*"(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)"').Groups[1].Value
if (-not $version) { throw 'Could not read the package version.' }

New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
$package = Join-Path $OutputDirectory "Dayward-v$version-windows-x64.zip"
$license = (Resolve-Path -LiteralPath "$PSScriptRoot/../LICENSE").Path
$notices = Join-Path $OutputDirectory 'THIRD-PARTY-NOTICES.txt'
& "$PSScriptRoot/New-Notices.ps1" -OutputPath $notices
$stagedZip = Join-Path $OutputDirectory ("dayward-" + [guid]::NewGuid().ToString('N') + '.zip')
try {
    Compress-Archive -LiteralPath $exe,$guide,$license,$notices -DestinationPath $stagedZip -CompressionLevel Optimal
    Move-Item -LiteralPath $stagedZip -Destination $package -Force
    $hash = (Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash.ToLowerInvariant()
    # The Windows build hands this file to sha256sum on the Linux release runner.
    "$hash  $([IO.Path]::GetFileName($package))`n" | Set-Content -LiteralPath "$package.sha256" -Encoding ascii -NoNewline
    Get-Item -LiteralPath $package,"$package.sha256"
} finally {
    if (Test-Path -LiteralPath $stagedZip) { Remove-Item -LiteralPath $stagedZip }
}
