# Stage a separate Release build, leaving the normal single-instance executable intact.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$target = Join-Path $root 'target'
$benchmark = Join-Path $target 'release/dayward-bench.exe'
if (Get-Process -Name dayward-bench -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $benchmark }) {
    throw 'A benchmark is still sampling this executable. Wait for it to finish before rebuilding.'
}
$stage = Join-Path $target ('bench-src-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
foreach ($item in 'Cargo.toml','Cargo.lock','build.rs','dayward.rc','dayward.manifest','src','design') {
    Copy-Item -LiteralPath (Join-Path $root $item) -Destination $stage -Recurse
}
function Set-BenchmarkSource([string]$File, [string]$Old, [string]$New) {
    $path = Join-Path $stage $File
    $text = [IO.File]::ReadAllText($path)
    if ($text.Split($Old, [StringSplitOptions]::None).Count -ne 2) { throw "Unexpected benchmark source in $File" }
    [IO.File]::WriteAllText($path, $text.Replace($Old, $New))
}
Set-BenchmarkSource 'Cargo.toml' '[package]' "[[bin]]`nname = `"dayward-bench`"`npath = `"src/main.rs`"`n[package]`nautobins = false"
Set-BenchmarkSource 'src/main.rs' '"Local\\Dayward.MemberStore".to_owned()' 'format!("Local\\Dayward.Bench.{}", std::process::id())'
Set-BenchmarkSource 'src/tray.rs' '"Dayward.MemberStore.Tray".to_owned()' 'format!("Dayward.Bench.{}.Tray", std::process::id())'
Set-BenchmarkSource 'src/login.rs' 'Software\Microsoft\Windows\CurrentVersion\Run' 'Software\Dayward.Benchmark'
Set-BenchmarkSource 'src/main.rs' 'fn main() {' 'fn main() {
    if std::env::var_os("DAYWARD_BENCH_PROFILE").is_none()
        || std::env::var_os("DAYWARD_BENCH_PROFILE") != std::env::var_os("LOCALAPPDATA") { return; }'
Push-Location $root
try {
    # Staged manifests share a target directory. Give only the final binary
    # a unique fingerprint so Cargo cannot reuse an older staged executable.
    $stamp = Split-Path -Leaf $stage
    cargo rustc --bin dayward-bench --release --locked --offline --manifest-path "$stage/Cargo.toml" --target-dir $target -- "-Cmetadata=$stamp"
    if ($LASTEXITCODE) { throw 'Benchmark build failed' }
} finally { Pop-Location }
Get-FileHash -LiteralPath $benchmark
