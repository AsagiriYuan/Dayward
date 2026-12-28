#Requires -Version 7.0
[CmdletBinding()]
param(
    [string]$OutputDirectory = "$PSScriptRoot/../target/packages",
    [string]$Repository = 'AsagiriYuan/Dayward'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$meta = cargo metadata --manifest-path "$root/Cargo.toml" --locked --format-version 1 --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -or !$meta.packages[0].version) { throw 'Cannot determine package version.' }
$tag = "v$($meta.packages[0].version)"
$name = "Dayward-$tag-windows-x64.zip"
$zip = Join-Path $OutputDirectory $name
$hash = (Get-FileHash -LiteralPath $zip).Hash.ToLowerInvariant()
if ((Get-Content -LiteralPath "$zip.sha256" -Raw) -cne "$hash  $name`n") {
    throw "Checksum mismatch for $name"
}

# Only use the current entry. Published headings can link to an older release.
$sections = (Get-Content -LiteralPath "$root/CHANGELOG.md" -Raw) -csplit '(?m)^## '
if ($sections.Count -lt 2) { throw 'No release entry found.' }
$heading, $entry = $sections[1] -split '\r?\n', 2
if (($heading -split '\s+')[0] -cne $tag -or [string]::IsNullOrWhiteSpace($entry)) {
    throw "First changelog entry must start with ## $tag and include release notes."
}
$base = "https://github.com/$Repository"
$blob = "$base/blob/$tag"
$changes = $entry.Trim().Replace('](docs/', "]($blob/docs/")
$notes = @"
## 循日 Dayward · $tag · Windows 11 x64

下载 **$name**，完整解压后运行 **dayward.exe**。

$changes

[界面预览]($blob/docs/screenshots/studio/studio-light.png) · [使用手册]($blob/docs/guide.md) · [本版源码]($base/tree/$tag) · [更新记录]($blob/CHANGELOG.md)

SHA-256 · $hash
"@
$notes | Set-Content -LiteralPath (Join-Path $OutputDirectory 'notes.md') -Encoding utf8NoBOM
