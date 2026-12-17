# Run in pwsh on an interactive Windows desktop against a packaged Altro build.
# Only the disposable profile and the generated local document are used.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
node -e "if (!require('fs').readFileSync(process.argv[1]).includes('ALTRO_QA_PROFILE')) process.exit(1)" $exe
if ($LASTEXITCODE) { throw 'Expected an Altro build with isolated QA profiles' }

Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class AltroToolsInput {
  [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] public static extern void keybd_event(byte k,byte scan,uint flags,UIntPtr extra);
  [DllImport("user32")] public static extern uint MapVirtualKey(uint key,uint mode);
  [DllImport("user32")] public static extern void mouse_event(uint m,int x,int y,int data,UIntPtr info);
  [DllImport("user32")] public static extern IntPtr WindowFromPoint(System.Drawing.Point point);
  [DllImport("user32")] public static extern IntPtr GetAncestor(IntPtr w,uint flag);
}
'@

function Assert-AltroFocus {
    if (!$window -or [AltroToolsInput]::GetForegroundWindow() -ne $window) {
        throw 'QA window lost focus'
    }
}
function Send-AltroKeys([string]$keys) {
    Assert-AltroFocus
    [System.Windows.Forms.SendKeys]::SendWait($keys)
    Start-Sleep -Milliseconds 250
}
function Send-AltroKeyEvent([byte]$key, [uint32]$flags) {
    [AltroToolsInput]::keybd_event($key,[AltroToolsInput]::MapVirtualKey($key,0),$flags,[UIntPtr]::Zero)
}
function Open-AltroFind {
    Assert-AltroFocus
    Send-AltroKeyEvent 17 0
    try {
        Start-Sleep -Milliseconds 60
        Send-AltroKeyEvent 70 0
        Send-AltroKeyEvent 70 2
        Start-Sleep -Milliseconds 60
    } finally { Send-AltroKeyEvent 17 2 }
}
function Find-AltroControl([string]$name) {
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $name)
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}
function Wait-AltroControl([string]$name) {
    $deadline = [DateTime]::UtcNow.AddSeconds(8)
    do {
        $control = Find-AltroControl $name
        if ($control) { return $control }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    $nodes = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition)
    $visible = $nodes | ForEach-Object { $_.Current.Name } |
        Where-Object { $_ -and $_ -notmatch 'file:|[\\/].*AppData' } | Select-Object -First 65
    throw "Not found in Altro: $name. QA controls: $($visible -join ' | ')"
}
function Select-AltroControl([string]$name) {
    $rect = (Wait-AltroControl $name).Current.BoundingRectangle
    $point = [System.Drawing.Point]::new($rect.X+$rect.Width/2, $rect.Y+$rect.Height/2)
    Assert-AltroFocus
    if ([AltroToolsInput]::GetAncestor([AltroToolsInput]::WindowFromPoint($point),2) -ne $window) {
        throw "Control outside QA window: $name"
    }
    [System.Windows.Forms.Cursor]::Position = $point
    Start-Sleep -Milliseconds 120
    [AltroToolsInput]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    [AltroToolsInput]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
    Start-Sleep -Milliseconds 350
}

$previous = $env:ALTRO_QA_PROFILE
$original = [System.Windows.Forms.Cursor]::Position
$env:ALTRO_QA_PROFILE = [guid]::NewGuid().ToString('N')
try {
    $dir = New-Item -ItemType Directory -Path "$env:APPDATA/com.altro.altro-qa-$env:ALTRO_QA_PROFILE"
    New-Item -ItemType File -Path "$dir/welcome-done" | Out-Null
    $fixture = Join-Path $dir.FullName 'tools.html'
    Set-Content -LiteralPath $fixture -Encoding utf8 -Value @'
<!doctype html><html lang="en"><head><title>Inspector QA</title>
<style>body{font-family:Arial;color:#123} main{padding:25px} h1{color:#258}</style></head>
<body><main id="box"><h1>Needle</h1><p>needle 2</p><p>needle 3</p></main>
<script>console.log("fixture")</script></body></html>
'@
    $process = Start-Process -FilePath $exe -ArgumentList "--open `"$fixture`"" -WindowStyle Hidden -PassThru
    for ($i=0; $i -lt 60; $i++) {
        Start-Sleep -Milliseconds 200
        $process.Refresh()
        if ($process.HasExited) { throw 'QA process stopped' }
        if ($process.MainWindowHandle) { break }
    }
    $window = $process.MainWindowHandle
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
    $null = Wait-AltroControl 'Needle'
    $null = Wait-AltroControl 'Адресная строка'
    $shell = New-Object -ComObject WScript.Shell
    $null = $shell.AppActivate($process.Id)
    $null = [AltroToolsInput]::SetForegroundWindow($window)
    Start-Sleep -Milliseconds 1200
    Send-AltroKeys '{F12}'
    $panel = Wait-AltroControl 'Инструменты разработчика'
    $null = Wait-AltroControl 'Стили элемента'
    if ($panel.Current.BoundingRectangle.Left -lt $root.Current.BoundingRectangle.Left + 280) {
        throw 'Inspector did not dock on the right'
    }
    Write-Output 'PASS docked HTML inspector'
    Open-AltroFind
    $null = Wait-AltroControl 'Найти на странице'
    Start-Sleep -Milliseconds 250
    Send-AltroKeys 'needle'
    $null = Wait-AltroControl '1 / 3'
    Send-AltroKeys '{ENTER}'
    $null = Wait-AltroControl '2 / 3'
    Send-AltroKeys '+{ENTER}'
    $null = Wait-AltroControl '1 / 3'
    Send-AltroKeys '{ESC}'
    if (Find-AltroControl 'Найти на странице') { throw 'Search did not close' }
    Write-Output 'PASS search count and both directions'
    Select-AltroControl 'Выбрать элемент на странице'
    Select-AltroControl 'Needle'
    $null = Wait-AltroControl 'h1'
    if (Find-AltroControl 'Выбор элемента недоступен') { throw 'Picker did not finish' }
    Select-AltroControl 'Стили элемента'
    Send-AltroKeys 'color:red'
    Send-AltroKeys '{ENTER}'
    $null = Wait-AltroControl 'Развернуть <h1 style="color:red">Needle</h1>'
    Write-Output 'PASS element selection, inline CSS and live HTML'
    Select-AltroControl 'Консоль'
    $null = Wait-AltroControl 'fixture'
    Send-AltroKeys '6*7'
    Send-AltroKeys '{ENTER}'
    $null = Wait-AltroControl '42'
    Send-AltroKeys '{F12}'
    if (Find-AltroControl 'Инструменты разработчика') { throw 'F12 did not close the panel' }
    Write-Output 'PASS console and F12 toggle'
} finally {
    $env:ALTRO_QA_PROFILE = $previous
    [System.Windows.Forms.Cursor]::Position = $original
    if ($process -and !$process.HasExited) { $null = $process.CloseMainWindow() }
}
