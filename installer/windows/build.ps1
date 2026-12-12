[CmdletBinding()]
param([string]$WixBin, [string]$LicenseEn, [string]$LicenseRu, [switch]$PackageOnly,
      [string]$SigningThumbprint, [string]$TimestampUrl = 'http://timestamp.digicert.com')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$target = Join-Path $root 'src-tauri\target\x86_64-pc-windows-msvc\release'
$browser = Join-Path $target 'Altro Browser.exe'
$out = Join-Path $target 'bundle\wizard'
$work = Join-Path $target 'altro-setup-build'
$icon = Join-Path $root 'src-tauri\icons\icon.ico'
$version = (Get-Content "$root\src-tauri\tauri.conf.json" -Encoding UTF8 -Raw | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$' -or ([version]$version).Major -gt 255 -or ([version]$version).Minor -gt 255 -or ([version]$version).Build -gt 65535) { throw "Not an MSI product version: $version" }
if ($LicenseRu -and !$LicenseEn) { throw 'Supply LicenseEn as the fallback language.' }
function Invoke-Tool($exe, [string[]]$arguments) {
    & $exe @arguments
    if ($LASTEXITCODE -ne 0) { throw "$exe exited with $LASTEXITCODE" }
}
if (!$WixBin) {
    $WixBin = @("$env:LOCALAPPDATA\tauri\WixTools314", "$env:WIX\bin", "${env:ProgramFiles(x86)}\WiX Toolset v3.14\bin") |
        Where-Object { Test-Path (Join-Path $_ 'candle.exe') } | Select-Object -First 1
}
if (!$WixBin -or !(Test-Path "$WixBin\light.exe")) { throw 'Install WiX 3.14.1 (candle/light) or pass -WixBin with its tools directory.' }
$csc = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if (!(Test-Path $csc)) { throw '.NET Framework 4.x x64 C# compiler not found.' }
if ($SigningThumbprint) { $sign = (Get-Command signtool.exe -ErrorAction Stop).Source }
function Sign-File($path) {
    if ($SigningThumbprint) {
        Invoke-Tool $sign @('sign','/sha1',$SigningThumbprint,'/fd','SHA256','/tr',$TimestampUrl,'/td','SHA256',$path)
        Invoke-Tool $sign @('verify','/pa',$path)
    }
}
New-Item $work,$out -ItemType Directory -Force | Out-Null
if (!$PackageOnly) {
    $oldChannel = $env:VITE_ALTRO_INSTALLER
    Push-Location $root
    try {
        $env:VITE_ALTRO_INSTALLER = 'msi'
        Invoke-Tool 'node.exe' @('node_modules/@tauri-apps/cli/tauri.js','build','--no-bundle','--target','x86_64-pc-windows-msvc')
    } finally { $env:VITE_ALTRO_INSTALLER = $oldChannel; Pop-Location }
}
if (!(Test-Path $browser) -or (Get-Item $browser).VersionInfo.ProductVersion -ne $version) { throw "Missing or wrong-version x64 MSI-channel payload: $browser" }
$payload = Join-Path $work 'Altro Browser.exe'
Copy-Item $browser $payload -Force
Sign-File $payload
# Same version -> same ProductCode (maintenance); new version -> major upgrade.
$sha = [Security.Cryptography.SHA256]::Create()
try { $hash = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes("com.altro.browser/msi/x64/$version")) } finally { $sha.Dispose() }
$product = ([guid]::new([byte[]]$hash[0..15])).ToString('B').ToUpperInvariant()
Invoke-Tool "$WixBin\candle.exe" @('-nologo',"-dVersion=$version","-dProductId=$product","-dBrowser=$payload","-dIcon=$icon",'-out',"$work\Product.wixobj","$PSScriptRoot\Product.wxs")
$msi = Join-Path $work 'AltroBrowser.msi'
# ICE57 treats DesktopFolder/ProgramMenuFolder as exclusively per-user, though
# MSI 5 redirects both these folders and HKMU in dual-purpose packages. Keep
# ICE105 (dual-purpose validation) and the other validation checks enabled.
Invoke-Tool "$WixBin\light.exe" @('-nologo','-spdb','-sice:ICE57','-out',$msi,"$work\Product.wixobj")
Sign-File $msi
@"
using System.Reflection;
[assembly: AssemblyTitle("Altro Browser Setup")]
[assembly: AssemblyProduct("Altro Browser")]
[assembly: AssemblyCompany("Altro")]
[assembly: AssemblyVersion("$version.0")]
[assembly: AssemblyFileVersion("$version.0")]
namespace Altro.Setup { internal static class Build { internal const string Version = "$version", ProductCode = "$product"; } }
"@ | Set-Content "$work\Build.cs" -Encoding UTF8
$setup = Join-Path $work 'AltroSetup.exe'
$flags = @('/nologo','/target:winexe','/platform:x64','/optimize+','/codepage:65001',"/out:$setup","/win32icon:$icon","/win32manifest:$PSScriptRoot\Setup.manifest",'/r:System.Windows.Forms.dll','/r:System.Drawing.dll',"/resource:$msi,AltroBrowser.msi","/resource:$root\app-icon-128.png,logo.png")
foreach ($lang in @('en','ru')) {
    $path = if ($lang -eq 'en') { $LicenseEn } else { $LicenseRu }
    if ($path) {
        $file = Get-Item -LiteralPath $path
        if (!$file.Length) { throw "Empty license: $path" }
        $flags += "/resource:$($file.FullName),license.$lang"
    }
}
Invoke-Tool $csc ($flags + @("$work\Build.cs","$PSScriptRoot\Engine.cs","$PSScriptRoot\Setup.cs"))
Sign-File $setup
Copy-Item $setup $out -Force
Write-Host "Installer: $out\AltroSetup.exe"
if (!$SigningThumbprint) { Write-Host 'Unsigned test build. Use Authenticode before distribution.' }
