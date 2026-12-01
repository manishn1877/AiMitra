$ErrorActionPreference = 'Stop'
$packageArgs = @{
  packageName    = 'aimitra'
  fileType       = 'exe'
  url64bit       = 'https://github.com/manishn1877/AiMitra/releases/download/v0.2.0/AiMitra_0.2.0_x64-setup.exe'
  checksum64     = 'bc0af58ada25b7f12b7037eb37e9d7a78161523f9731870ad57ee4bf67d45f9e'
  checksumType64 = 'sha256'
  silentArgs     = '/S'
  validExitCodes = @(0)
}
Install-ChocolateyPackage @packageArgs
