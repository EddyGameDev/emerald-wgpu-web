# Build the WebAssembly module and the wasm-bindgen JS glue.
# Requires: wasm-bindgen-cli 0.2.130 (same version as the wasm-bindgen crate).
$ErrorActionPreference = 'Stop'

cargo build --release --target wasm32-unknown-unknown -p emerald-wasm
if ($LASTEXITCODE -ne 0) { throw 'wasm build failed' }

New-Item -ItemType Directory -Force -Path 'web/pkg' | Out-Null
wasm-bindgen --out-dir web/pkg --target web --no-typescript `
  target/wasm32-unknown-unknown/release/emerald_wasm.wasm
if ($LASTEXITCODE -ne 0) { throw 'wasm-bindgen failed' }

Write-Host 'Web build ready in web/ - serve it with: python -m http.server 8080'
