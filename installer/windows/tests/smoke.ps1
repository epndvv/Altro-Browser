[CmdletBinding()]
param([string]$WixBin = "$env:LOCALAPPDATA\tauri\WixTools314", [switch]$Wizard)
$ErrorActionPreference = 'Stop'
$source = Split-Path $PSScriptRoot
$root = (Resolve-Path "$source\..\..").Path
$release = "$root\src-tauri\target\x86_64-pc-windows-msvc\release"
$id = [guid]::NewGuid().ToString('N')
$family = [guid]::NewGuid().ToString('B').ToUpperInvariant()
$temp = New-Item -ItemType Directory "$release\altro-setup-build\smoke-$id"
$folder = "$env:LOCALAPPDATA\Altro Wizard QA $id\Папка с пробелами"
$csc = "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
function Tool($exe, [string[]]$argv) {
    & $exe @argv
    if ($LASTEXITCODE -ne 0) { throw "$exe exited with $LASTEXITCODE; logs: $temp" }
}
# All MSI resources are isolated from the real product, including component IDs.
$wxs = (Get-Content "$source\Product.wxs" -Raw -Encoding UTF8).Replace('Altro Browser','Altro Wizard QA').Replace('AltroBrowser',"AltroQA$id").Replace('Software\Altro\',"Software\AltroQA$id\").Replace('08B3C406-2E04-4FE4-849C-268C39CF041B',$family.Trim('{}'))
$wxs = [regex]::Replace($wxs,'Guid="[0-9A-F-]{36}"',{ 'Guid="' + [guid]::NewGuid().ToString().ToUpperInvariant() + '"' })
# Shortcuts and the RegisteredApplications value must also be unique per run.
$wxs = $wxs.Replace('Name="Altro Wizard QA"',"Name=`"Altro Wizard QA $id`"")
$wxs | Set-Content "$temp\Product.wxs" -Encoding UTF8
(Get-Content "$source\Engine.cs" -Raw -Encoding UTF8).Replace('{08B3C406-2E04-4FE4-849C-268C39CF041B}',$family).Replace('Uninstall\Altro Browser',"Uninstall\AltroQA$id") | Set-Content "$temp\Engine.cs" -Encoding UTF8
$oldCode = $null
$nsisCreated = $false
try {
    foreach ($v in '1.0.0','2.0.0') {
        $code = [guid]::NewGuid().ToString('B').ToUpperInvariant()
        if (!$oldCode) { $oldCode = $code }
        # Distinct versioned files ensure the rollback assertion checks actual
        # restoration of overwritten bytes, not just the old ARP entry.
        "using System.Reflection; [assembly: AssemblyFileVersion(`"$v.0`")] class QA { static void Main() { System.IO.File.WriteAllText(@`"$temp\launched.txt`", `"$v`"); } }" | Set-Content "$temp\Payload.cs" -Encoding UTF8
        Tool $csc @('/nologo','/platform:x64',"/out:$temp\Payload.exe","/resource:$release\Altro Browser.exe,fixture","$temp\Payload.cs")
        Tool "$WixBin\candle.exe" @('-nologo',"-dVersion=$v","-dProductId=$code","-dBrowser=$temp\Payload.exe","-dIcon=$root\src-tauri\icons\icon.ico",'-out',"$temp\$v.wixobj","$temp\Product.wxs")
        Tool "$WixBin\light.exe" @('-nologo','-spdb','-sice:ICE57','-out',"$temp\$v.msi","$temp\$v.wixobj")
        "namespace Altro.Setup { static class Build { internal const string ProductCode = `"$code`", Version = `"$v`"; } }" | Set-Content "$temp\Build.cs" -Encoding UTF8
        Tool $csc @('/nologo','/platform:x64','/codepage:65001',"/out:$temp\$v.exe","/resource:$temp\$v.msi,AltroBrowser.msi","$temp\Build.cs","$temp\Engine.cs","$PSScriptRoot\Transaction.cs")
    }
    Tool "$temp\1.0.0.exe" @('install',$folder,"$temp\install.log")
    $oldHash = (Get-FileHash "$folder\Altro Wizard QA.exe").Hash
    Tool "$temp\2.0.0.exe" @('cancel',$folder,"$temp\rollback.log")
    if ((Get-FileHash "$folder\Altro Wizard QA.exe").Hash -ne $oldHash) { throw 'Rollback did not restore the previous file.' }
    if ($Wizard) {
        # A second NSIS registration in a different folder must not block MSI.
        # Engine.cs above has been redirected to this unique test-only key.
        $nsisKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\AltroQA$id"
        $nsisFolder = "$folder-nsis"
        New-Item -Path $nsisKey -ErrorAction Stop | Out-Null
        $nsisCreated = $true
        New-ItemProperty -LiteralPath $nsisKey -Name InstallLocation -Value ('"' + $nsisFolder + '"') | Out-Null
        New-ItemProperty -LiteralPath $nsisKey -Name UninstallString -Value ('"' + $nsisFolder + '\uninstall.exe"') | Out-Null
        (Get-Content "$source\Setup.cs" -Raw -Encoding UTF8).Replace('Altro Browser','Altro Wizard QA').Replace('AltroBrowser.Setup.08B3C406',"AltroQA.Setup.$id") | Set-Content "$temp\Setup.cs" -Encoding UTF8
        Tool $csc @('/nologo','/target:winexe','/platform:x64','/codepage:65001',"/out:$temp\Wizard.exe",'/r:System.Windows.Forms.dll','/r:System.Drawing.dll',"/resource:$temp\2.0.0.msi,AltroBrowser.msi","/resource:$root\app-icon-128.png,logo.png","$temp\Build.cs","$temp\Engine.cs","$temp\Setup.cs")
        # Match Tauri's passive EXE command line. No wizard buttons may be required.
        $p=Start-Process -FilePath "$temp\Wizard.exe" -ArgumentList '/P /UPDATE /R /ARGS' -WindowStyle Hidden -PassThru
        try {
            if (!$p.WaitForExit(60000)) {throw 'Passive update did not finish without interaction'}
            if ($p.ExitCode -ne 0) {throw "Passive update failed: $($p.ExitCode)"}
            $deadline=[DateTime]::UtcNow.AddSeconds(15)
            while (!(Test-Path "$temp\launched.txt") -and [DateTime]::UtcNow -lt $deadline) {Start-Sleep -Milliseconds 100}
            if (!(Test-Path "$temp\launched.txt") -or (Get-Content "$temp\launched.txt") -ne '2.0.0') {throw 'Wizard did not launch the upgraded payload'}
            if ((Get-ItemProperty -LiteralPath $nsisKey).InstallLocation -ne ('"' + $nsisFolder + '"')) { throw 'NSIS registration changed' }
            Write-Host 'Passed: /UPDATE upgraded MSI and launched 2.0.0 alongside a separate NSIS registration.'
        } finally { if (!$p.HasExited) {$p.Kill(); $p.WaitForExit()} }
    } else { Tool "$temp\2.0.0.exe" @('install',$folder,"$temp\upgrade.log") }
    # Simulate a previous build with identical file version but different bytes.
    $installed = "$folder\Altro Wizard QA.exe"
    $expected = (Get-FileHash $installed).Hash
    Tool $csc @('/nologo','/platform:x64',"/out:$temp\Earlier.exe","$temp\Payload.cs")
    Copy-Item "$temp\Earlier.exe" $installed -Force
    Tool "$temp\2.0.0.exe" @('change',$folder,"$temp\maintenance.log")
    if ((Get-FileHash $installed).Hash -ne $expected) { throw 'Equal-version repair did not refresh the executable.' }
    Tool "$temp\2.0.0.exe" @('remove',$folder,"$temp\remove.log")
    Write-Host "Passed: per-user install, cancelled upgrade, upgrade, maintenance, removal. Logs: $temp"
} finally {
    if ($nsisCreated) { Remove-Item -LiteralPath $nsisKey -ErrorAction Stop }
    foreach ($product in @($oldCode,$code) | Where-Object { $_ } | Select-Object -Unique) {
        $arp = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
        if (Test-Path $arp) { Start-Process msiexec.exe -WindowStyle Hidden -ArgumentList @('/x',$product,'/qn','REBOOT=ReallySuppress') -Wait }
    }
    $parent = Split-Path $folder
    if ([IO.Directory]::Exists($parent) -and ![IO.Directory]::EnumerateFileSystemEntries($parent).GetEnumerator().MoveNext()) { [IO.Directory]::Delete($parent) }
}
