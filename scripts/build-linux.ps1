# Static Linux builds of the relay and the router forwarder, into dist\linux.
# rust-lld links musl without a cross toolchain; blake3 is built without C (pure).
#   rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
#   .\scripts\build-linux.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$out = Join-Path $root 'dist\linux'
New-Item -ItemType Directory -Force $out | Out-Null

$env:CARGO_FEATURE_PURE = '1'
foreach ($t in 'x86_64', 'aarch64') {
    $triple = "$t-unknown-linux-musl"
    Set-Item "env:CARGO_TARGET_$($triple.ToUpper().Replace('-', '_'))_LINKER" 'rust-lld'
    & cargo build --release -p openlag-relay -p openlag-fwd --target $triple 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE) { throw "cargo build for $triple failed" }
    foreach ($bin in 'openlag-relay', 'openlag-fwd') {
        Copy-Item (Join-Path $root "target\$triple\release\$bin") (Join-Path $out "$bin-$t")
    }
}
Remove-Item env:CARGO_FEATURE_PURE
Get-ChildItem $out | ForEach-Object {
    '{0,-24} {1,9:N0} bytes  sha256 {2}' -f $_.Name, $_.Length, (Get-FileHash $_.FullName).Hash.ToLower()
}
