<#
 Builds an "offline pack" folder for AiMitra: installer + engine zip + model + checksums.
 Run on a computer WITH internet, then copy the folder to a USB stick.

 NOTE: this helper has not been tested on real hardware yet. Review it before use.
 Usage:  powershell -ExecutionPolicy Bypass -File scripts/make-offline-pack.ps1 -Out AiMitra-offline
#>
param(
  [string]$Out = "AiMitra-offline",
  [string]$ModelUrl = "https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF/resolve/main/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf"
)
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $Out | Out-Null

function Get-Asset($repo, $pattern, [bool]$pre) {
  $rels = Invoke-RestMethod "https://api.github.com/repos/$repo/releases?per_page=10"
  foreach ($r in $rels) {
    if ($r.prerelease -and -not $pre) { continue }
    $a = $r.assets | Where-Object { $_.name -like $pattern } | Select-Object -First 1
    if ($a) { return $a }
  }
  throw "No asset matching $pattern in $repo"
}

$app = Get-Asset "manishn1877/AiMitra" "*x64-setup.exe" $true
$eng = Get-Asset "ggml-org/llama.cpp" "llama-*-bin-win-cpu-x64.zip" $false
foreach ($a in @($app, $eng)) {
  Write-Host "Downloading $($a.name)"
  Invoke-WebRequest $a.browser_download_url -OutFile (Join-Path $Out $a.name)
}
$model = Split-Path $ModelUrl -Leaf
Write-Host "Downloading $model"
Invoke-WebRequest $ModelUrl -OutFile (Join-Path $Out $model)

Get-ChildItem $Out -File | Where-Object { $_.Name -ne "SHA256SUMS.txt" } | ForEach-Object {
  "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash, $_.Name
} | Set-Content (Join-Path $Out "SHA256SUMS.txt")
Write-Host "Done. Copy '$Out' to a USB stick and follow docs/OFFLINE_INSTALL.md"
