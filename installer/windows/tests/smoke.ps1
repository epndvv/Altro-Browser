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
        (Get-Content "$source\Setup.cs" -Raw -Encoding UTF8).Replace('Altro Browser','Altro Wizard QA').Replace('AltroBrowser.Setup.08B3C406',"AltroQA.Setup.$id") | Set-Content "$temp\Setup.cs" -Encoding UTF8
        Tool $csc @('/nologo','/target:winexe','/platform:x64','/codepage:65001',"/out:$temp\Wizard.exe",'/r:System.Windows.Forms.dll','/r:System.Drawing.dll',"/resource:$temp\2.0.0.msi,AltroBrowser.msi","/resource:$root\app-icon-128.png,logo.png","$temp\Build.cs","$temp\Engine.cs","$temp\Setup.cs")
        Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class WizardButtons {
    delegate bool Visit(IntPtr hwnd, IntPtr param);
    [DllImport("user32")] static extern bool EnumChildWindows(IntPtr parent, Visit visit, IntPtr param);
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd,StringBuilder s,int n);
    [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,StringBuilder s,int n);
    [DllImport("user32")] static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32")] static extern bool PostMessage(IntPtr hwnd,uint msg,IntPtr wp,IntPtr lp);
    public static bool Click(IntPtr form,string caption) {
        bool clicked=false;
        EnumChildWindows(form,delegate(IntPtr hwnd,IntPtr unused) {
            var s=new StringBuilder(128); GetClassName(hwnd,s,s.Capacity);
            if (s.ToString().IndexOf("BUTTON",StringComparison.OrdinalIgnoreCase)<0) return true;
            GetWindowText(hwnd,s,s.Capacity);
            if (s.ToString().Replace("&","")==caption && IsWindowEnabled(hwnd) && IsWindowVisible(hwnd))
                clicked=PostMessage(hwnd,0xF5,IntPtr.Zero,IntPtr.Zero); // BM_CLICK on this wizard only
            return !clicked;
        },IntPtr.Zero);
        return clicked;
    }
}
'@
        $p=Start-Process "$temp\Wizard.exe" -ArgumentList '/UPDATE /lang:en' -PassThru
        try {
            foreach ($caption in 'Next','Next','Install','Finish') {
                $deadline=[DateTime]::UtcNow.AddSeconds(35)
                do {
                    $p.Refresh(); if ($p.HasExited) {throw "Wizard exited early: $($p.ExitCode)"}
                    $clicked=$p.MainWindowHandle -ne 0 -and [WizardButtons]::Click($p.MainWindowHandle,$caption)
                    if (!$clicked) {Start-Sleep -Milliseconds 150}
                } until ($clicked -or [DateTime]::UtcNow -gt $deadline)
                if (!$clicked) {throw "Wizard did not offer $caption"}
                Start-Sleep -Milliseconds 250
            }
            if (!$p.WaitForExit(5000) -or $p.ExitCode -ne 0) {throw "Wizard did not finish: $($p.ExitCode)"}
            $deadline=[DateTime]::UtcNow.AddSeconds(15)
            while (!(Test-Path "$temp\launched.txt") -and [DateTime]::UtcNow -lt $deadline) {Start-Sleep -Milliseconds 100}
            if (!(Test-Path "$temp\launched.txt") -or (Get-Content "$temp\launched.txt") -ne '2.0.0') {throw 'Wizard did not launch the upgraded payload'}
            Write-Host 'Passed: /UPDATE wizard launched the installed 2.0.0 payload.'
        } finally { if (!$p.HasExited) {$p.Kill(); $p.WaitForExit()} }
    } else { Tool "$temp\2.0.0.exe" @('install',$folder,"$temp\upgrade.log") }
    Tool "$temp\2.0.0.exe" @('change',$folder,"$temp\maintenance.log")
    Tool "$temp\2.0.0.exe" @('remove',$folder,"$temp\remove.log")
    Write-Host "Passed: per-user install, cancelled upgrade, upgrade, maintenance, removal. Logs: $temp"
} finally {
    foreach ($product in @($oldCode,$code) | Where-Object { $_ } | Select-Object -Unique) {
        $arp = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
        if (Test-Path $arp) { Start-Process msiexec.exe -ArgumentList @('/x',$product,'/qn','REBOOT=ReallySuppress') -Wait }
    }
    $parent = Split-Path $folder
    if ([IO.Directory]::Exists($parent) -and ![IO.Directory]::EnumerateFileSystemEntries($parent).GetEnumerator().MoveNext()) { [IO.Directory]::Delete($parent) }
}
