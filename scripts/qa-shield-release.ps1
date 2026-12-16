# Run with pwsh -File after npm run release:windows. Test copies only, without
# registering an app, changing associations or navigating the user's profile.
[CmdletBinding()]
param(
    [ValidateSet('nsis','wizard')][string[]]$Channels = @('nsis','wizard'),
    [string]$SevenZip = "$env:ProgramFiles\7-Zip\7z.exe",
    [string]$Dark = "$env:LOCALAPPDATA\tauri\WixTools314\dark.exe",
    [string]$Packages
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$version = (Get-Content "$root\package.json" -Raw | ConvertFrom-Json).version
if (!$Packages) { $Packages = "$root\src-tauri\target\updates\v$version" }
if (Get-NetTCPConnection -State Listen -LocalPort 38942,38943 -ErrorAction SilentlyContinue) {
    throw 'QA ports are in use'
}

function Test-AltroPackage([string]$channel) {
    $id = [guid]::NewGuid().ToString('N')
    $qa = New-Item -ItemType Directory -Path (Join-Path $env:TEMP "altro-qa-$id")
    $exe = "$qa\Altro Browser.exe"
    if ($channel -eq 'nsis') {
        & $SevenZip e -y "-o$qa" "$Packages\AltroBrowser_$($version)_x64-setup.exe" 'Altro Browser.exe'
        if ($LASTEXITCODE) { throw 'NSIS extraction failed' }
    } else {
        $assembly = [Reflection.Assembly]::Load([IO.File]::ReadAllBytes("$Packages\AltroSetup.exe"))
        $msi = $assembly.GetManifestResourceStream('AltroBrowser.msi')
        $out = [IO.File]::Create("$qa\AltroBrowser.msi")
        try { $msi.CopyTo($out) } finally { $out.Dispose(); $msi.Dispose() }
        & $Dark -nologo -x "$qa\unpacked" "$qa\AltroBrowser.msi" -o "$qa\product.wxs"
        if ($LASTEXITCODE) { throw 'MSI extraction failed' }
        $product = ([xml](Get-Content "$qa\product.wxs" -Raw)).Wix.Product
        if ($product.Version -ne $version -or $product.Package.Platform -ne 'x64') { throw 'Wrong MSI version or platform' }
        Copy-Item "$qa\unpacked\File\BrowserExe" $exe
    }
    if ((Get-Item $exe).VersionInfo.ProductVersion -ne $version) { throw 'Wrong browser version' }
    # Never point the debugger at an executable without test profile support.
    node -e "if (!require('fs').readFileSync(process.argv[1]).includes('ALTRO_QA_PROFILE')) process.exit(1)" $exe
    if ($LASTEXITCODE) { throw 'Missing profile isolation support' }
    $env:ALTRO_QA_PROFILE = $id
    $env:ALTRO_QA_VERSION = $version
    $env:ALTRO_QA_CHANNEL = $channel
    $env:WEBVIEW2_USER_DATA_FOLDER = "$qa\wv"
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=38942 --host-resolver-rules="MAP altro-qa.test 127.0.0.1, MAP altro-qa-other.test 127.0.0.1"'
    $server = Start-Process node -ArgumentList """$PSScriptRoot\qa-webview-server.mjs"" ""$qa"" --http-only" -WindowStyle Hidden -PassThru
    try {
        $app = Start-Process $exe -WindowStyle Hidden -PassThru
        try {
            foreach ($mode in 'shield','fixture') {
                node "$PSScriptRoot\qa-webview.mjs" $mode
                if ($LASTEXITCODE) { throw "QA failed for $channel / $mode" }
            }
            $settings = Get-Content "$env:APPDATA\com.altro.altro-qa-$id\shield.json" -Raw | ConvertFrom-Json
            if ($settings.exceptions.Count -or !$settings.ads -or !$settings.trackers -or !$settings.popups) {
                throw 'Private site exception leaked or defaults not restored'
            }
            Write-Host "PASS Altro $version $channel / SHA256 $((Get-FileHash $exe).Hash)"
        } finally {
            if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }
        }
    } finally {
        if (!$server.HasExited) { $server.Kill(); $server.WaitForExit() }
    }
}

foreach ($channel in $Channels) { Test-AltroPackage $channel }
