#Requires -Version 7.0
[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputPath)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$manifest = "$root/Cargo.toml"
$platform = 'x86_64-pc-windows-msvc'
$meta = cargo metadata --locked --format-version 1 --manifest-path $manifest --filter-platform $platform
if ($LASTEXITCODE) { throw 'Cannot resolve dependencies' }
$packages = ($meta | ConvertFrom-Json -AsHashtable -Depth 100).packages
$tree = cargo tree --locked --manifest-path $manifest --target $platform --edges normal --prefix none --format '{p}'
if ($LASTEXITCODE) { throw 'Cannot identify Windows dependencies' }
$names = $tree | ForEach-Object { $_ -replace ' \(.*$','' } | Sort-Object -Unique
$deps = @($packages | Where-Object { $_.source -and $names -contains "$($_.name) v$($_.version)" } | Sort-Object name,version)
if ($deps.Count -ne ($names.Count - 1)) { throw 'Incomplete license inventory' }

$texts = [ordered]@{}
function Add-Notice([string]$name,[string]$path) {
    $body = (Get-Content -LiteralPath $path -Raw).Replace("`r`n","`n").Trim()
    if (!$body) { throw "Empty license: $name" }
    $key = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($body)))
    if (!$texts.Contains($key)) { $texts[$key] = @{Body=$body; Names=@()} }
    $texts[$key].Names += $name
}

Add-Notice 'Kubai Icons (design references)' "$root/design/icons/LICENSE-KUBAI.txt"
Add-Notice 'Simple Icons 13.21.0' "$root/design/icons/members/LICENSE.md"
Add-Notice 'Simple Icons disclaimer' "$root/design/icons/members/DISCLAIMER.md"
$dirs = @{}
foreach ($dep in $deps) { $dirs[$dep.name] = Split-Path $dep.manifest_path }
$lines = foreach ($dep in $deps) {
    $id = "$($dep.name) $($dep.version)"
    $dir = Split-Path $dep.manifest_path
    $files = @(Get-ChildItem -LiteralPath $dir -File | Where-Object Name -Match '^(LICEN[CS]E|COPYING|UNLICENSE|NOTICE)([_.-].+)?$')
    if (Test-Path -LiteralPath "$dir/LICENSES") {
        $files += Get-ChildItem -LiteralPath "$dir/LICENSES" -File | Where-Object Name -NotMatch '^LicenseRef-Slint-'
    }
    if (!$files.Count) {
        # Some crates share a workspace license which is absent from their .crate archive.
        $files = switch -Wildcard ($dep.name) {
            'taffy' { "$root/docs/licenses/taffy-MIT.txt" }
            'clipboard-win' { "$($dirs['error-code'])/LICENSE" } # BSL-1.0
            'lyon_*' { "$($dirs['const-field-offset'])/LICENSES/Apache-2.0.txt" }
            'mcu-*' { "$($dirs['mcu-material-color'])/LICENSE" }
            default { throw "Review missing license for $id" }
        }
    }
    foreach ($file in $files) { Add-Notice $id "$file" }
    "$id | $($dep.license) | https://crates.io/crates/$($dep.name)/$($dep.version)"
}
@(
    'Dayward | Third-party notices'
    'Slint components are used under GPL-3.0-only. Other components retain their own licenses.'
    'Platform marks belong to their respective owners. Dayward is not affiliated with the platforms.'
    ''
    $lines
    foreach ($entry in $texts.Values) {
        ''
        ('-' * 72)
        $entry.Names -join ', '
        ''
        $entry.Body
    }
) | Set-Content -LiteralPath $OutputPath -Encoding utf8NoBOM
Write-Host "Collected $($deps.Count) dependency entries and $($texts.Count) distinct notices."
