# Takewhale Chocolatey Installation Script

$ErrorActionPreference = 'Stop'

$packageName = 'takewhale'
$toolsDir = "$(Split-Path -parent $MyInvocation.MyCommand.Definition)"
$version = '0.9.0-rc.1'

# No native ARM64 Windows build is published; Windows 11 on ARM runs the
# x86_64 build under emulation, so every Windows machine gets that archive.
$arch = "x86_64"

$url = "https://github.com/winnyboy5/takewhale-core/releases/download/v${version}/takewhale-${version}-${arch}-windows.zip"
$checksum = 'PLACEHOLDER_CHECKSUM'
$checksumType = 'sha256'

$packageArgs = @{
  packageName   = $packageName
  unzipLocation = $toolsDir
  url64bit      = $url
  checksum64    = $checksum
  checksumType64= $checksumType
}

Install-ChocolateyZipPackage @packageArgs

# Create shim for takewhale.exe
$exePath = Join-Path $toolsDir "takewhale.exe"
if (Test-Path $exePath) {
    Install-BinFile -Name "takewhale" -Path $exePath
}
