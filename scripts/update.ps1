# Updates your AiMitra folder from GitHub and rebuilds it.
#   .\scripts\update.ps1            pull, install, check, build the installer
#   .\scripts\update.ps1 -NoBuild   pull and install only (then use: npm run tauri:dev)
# Your chats, documents and keys live in the app's data folder, not in this folder, so updating never touches them.
param([switch]$NoBuild, [string]$Branch = "main")
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

if (-not (Test-Path ".git")) { throw "This folder is not a git clone. Clone it first: git clone https://github.com/manishn1877/AiMitra.git" }
if (git status --porcelain) {
  Write-Host "You have local changes; saving them in a stash so nothing is lost."
  git stash push -u -m "before-update $(Get-Date -Format s)"
}
git fetch origin
git checkout $Branch
git pull --ff-only origin $Branch
npm ci
Write-Host "==> Checks"
npm test
if ($NoBuild) { Write-Host "Updated. Start it with: npm run tauri:dev"; exit 0 }
Write-Host "==> Building the installer (first build takes a while)"
npm run tauri:build
Write-Host "Done. Installer: src-tauri\target\release\bundle\"
