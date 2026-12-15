# Runs the same checks as CI so you can find problems before opening a pull request.
#   .\scripts\check.ps1          everything
#   .\scripts\check.ps1 -Fast    frontend only (no Rust toolchain needed)
param([switch]$Fast)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

function Step($name, $block) {
  Write-Host "==> $name"
  & $block
  if ($LASTEXITCODE -ne 0) { throw "$name failed" }
}

Step 'Frontend tests' { npm test }
Step 'Frontend type-check and build' { npm run build }
if ($Fast) { Write-Host 'Skipped Rust checks (-Fast).'; exit 0 }

Set-Location src-tauri
Step 'Rust formatting' { cargo fmt --all -- --check }
Step 'Rust lints' { cargo clippy --all-targets -- -D warnings }
Step 'Rust tests' { cargo test --locked }
Write-Host 'All checks passed.'
