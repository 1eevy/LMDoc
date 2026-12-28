$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
$WebDir = Join-Path $RootDir "apps\desktop\web"
$TauriDir = Join-Path $RootDir "apps\desktop\src-tauri"
$Target = "x86_64-pc-windows-msvc"

Write-Host "==> 1. Running Rust workspace tests & clippy (Windows amd64)" -ForegroundColor Cyan
Push-Location $RootDir
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
Pop-Location

Write-Host "==> 2. Building Vite frontend & running frontend checks" -ForegroundColor Cyan
Push-Location $WebDir
if (-not (Test-Path "node_modules")) {
    npm ci
}
npx tsc --noEmit
npm test
npm run build
Pop-Location

Write-Host "==> 3. Running clippy & building Tauri Windows amd64 release binary" -ForegroundColor Cyan
Push-Location $TauriDir
cargo clippy --target $Target --all-targets -- -D warnings
cargo build --release --target $Target
Pop-Location

$OutDir = Join-Path $RootDir "dist\windows-amd64"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$ExePath = Join-Path $TauriDir "target\$Target\release\lmdoc-desktop.exe"
if (-not (Test-Path $ExePath)) {
    throw "Expected binary not found: $ExePath"
}
Copy-Item $ExePath (Join-Path $OutDir "LMDoc.exe") -Force
Write-Host "==> Portable Windows amd64 binary ready at: $(Join-Path $OutDir 'LMDoc.exe')" -ForegroundColor Green

if (Get-Command cargo-tauri -ErrorAction SilentlyContinue) {
    Write-Host "==> 4. Building NSIS installer via cargo tauri bundle" -ForegroundColor Cyan
    Push-Location $TauriDir
    cargo tauri build --target $Target --bundles nsis
    Pop-Location
} else {
    Write-Host "==> Tip: install tauri-cli (`cargo install tauri-cli --version ^2`) to also generate NSIS Setup .exe" -ForegroundColor Yellow
}
