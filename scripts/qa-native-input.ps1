param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
if ($Executable -notmatch 'altro-qa-[a-z0-9]+[\\/]') { throw 'Expected an isolated QA executable' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class QAInput {
  [StructLayout(LayoutKind.Sequential)] public struct Point {public int x,y;}
  [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr w);
  [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] public static extern bool GetCursorPos(out Point p);
  [DllImport("user32")] public static extern bool ClientToScreen(IntPtr w,ref Point p);
  [DllImport("user32")] public static extern bool SetCursorPos(int x,int y);
  [DllImport("user32")] public static extern void keybd_event(byte key,byte scan,uint flags,UIntPtr extra);
  [DllImport("user32")] public static extern uint MapVirtualKey(uint key,uint mode);
  [DllImport("user32")] public static extern void mouse_event(uint flags,int x,int y,int data,UIntPtr extra);
}
'@
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=38942 --host-resolver-rules="MAP altro-qa.test 127.0.0.1"'
$p=Start-Process $Executable -PassThru
$original=New-Object QAInput+Point
$null=[QAInput]::GetCursorPos([ref]$original)
try {
  node scripts/qa-webview.mjs page
  if ($LASTEXITCODE) {throw 'Fixture unavailable'}
  $p.Refresh(); $w=$p.MainWindowHandle
  $null=[QAInput]::SetForegroundWindow($w)
  Start-Sleep -Milliseconds 250
  function Assert-Focus {if ($w -eq 0 -or [QAInput]::GetForegroundWindow() -ne $w) {throw 'QA window is not foreground'}}
  Assert-Focus
  $point=New-Object QAInput+Point; $point.x=240; $point.y=220
  $null=[QAInput]::ClientToScreen($w,[ref]$point); $null=[QAInput]::SetCursorPos($point.x,$point.y)
  [QAInput]::mouse_event(2,0,0,0,[UIntPtr]::Zero); [QAInput]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
  Assert-Focus
  $before=node scripts/qa-webview.mjs zoom
  [QAInput]::keybd_event(17,0,0,[UIntPtr]::Zero)
  try {[QAInput]::mouse_event(2048,0,0,120,[UIntPtr]::Zero)} finally {[QAInput]::keybd_event(17,0,2,[UIntPtr]::Zero)}
  Start-Sleep -Milliseconds 350
  $after=node scripts/qa-webview.mjs zoom
  if ([double]$after -le [double]$before) {throw "Wheel zoom: $before -> $after"}
  Write-Output "PASS native Ctrl+wheel ($before -> $after)"
  function Key([byte]$vk,[int]$flags) {[QAInput]::keybd_event($vk,[byte][QAInput]::MapVirtualKey($vk,0),$flags,[UIntPtr]::Zero)}
  function Ctrl([byte]$vk) { Key 17 0; Key $vk 0; Key $vk 2; Key 17 2 }
  Assert-Focus; Ctrl 48; Start-Sleep -Milliseconds 200
  $reset=node scripts/qa-webview.mjs zoom
  if ([double]$reset -ne [double]$before) {throw "Zoom reset: $reset"}
  Assert-Focus; Ctrl 187; Start-Sleep -Milliseconds 180
  if ([double](node scripts/qa-webview.mjs zoom) -le [double]$reset) {throw 'Ctrl+= did not zoom'}
  Assert-Focus; Ctrl 189; Start-Sleep -Milliseconds 180
  if ([double](node scripts/qa-webview.mjs zoom) -ne [double]$reset) {throw 'Ctrl+- did not undo zoom'}
  Assert-Focus; Key 16 0; Ctrl 187; Key 16 2; Start-Sleep -Milliseconds 180
  if ([double](node scripts/qa-webview.mjs zoom) -le [double]$reset) {throw 'Ctrl++ did not zoom'}
  Assert-Focus; Ctrl 48; Start-Sleep -Milliseconds 180
  # First item on the link's Win32 popup is the explicit background action.
  $selection=(node scripts/qa-webview.mjs selection) -split ' '
  $point.x=20; $point.y=100; $null=[QAInput]::ClientToScreen($w,[ref]$point); $null=[QAInput]::SetCursorPos($point.x,$point.y)
  Assert-Focus; [QAInput]::mouse_event(8,0,0,0,[UIntPtr]::Zero); [QAInput]::mouse_event(16,0,0,0,[UIntPtr]::Zero)
  Start-Sleep -Milliseconds 200
  Assert-Focus; Key 40 0; Key 40 2; Key 13 0; Key 13 2; Start-Sleep -Milliseconds 200
  $newSelection=(node scripts/qa-webview.mjs selection) -split ' '
  if ([int]$newSelection[0] -ne (1+[int]$selection[0]) -or $newSelection[1] -ne $selection[1] -or $newSelection[2] -notlike '*/other') {throw 'Context menu changed the wrong tab'}
  Write-Output 'PASS native context menu and keyboard page zoom'
  Assert-Focus; Ctrl 84; foreach($vk in 65,66,67) {Key $vk 0; Key $vk 2}; Start-Sleep -Milliseconds 250
  node scripts/qa-webview.mjs typed
  if ($LASTEXITCODE) {throw 'Immediate input lost'}
  Write-Output 'PASS native Ctrl+0 and Ctrl+T followed by input'
  function Check-Selection([int]$index) {
    Start-Sleep -Milliseconds 250
    $current=(node scripts/qa-webview.mjs selection) -split ' '
    if ([int]$current[3] -ne $index) {throw "Expected tab $index, got $($current[3])"}
  }
  $count=[int]((node scripts/qa-webview.mjs selection) -split ' ')[0]
  Assert-Focus; Ctrl 49; Check-Selection 1
  Assert-Focus; Key 16 0; Ctrl 9; Key 16 2; Check-Selection $count
  Assert-Focus; Ctrl 9; Check-Selection 1
  Assert-Focus; Ctrl 57; Check-Selection $count
  Write-Output 'PASS native cyclic and numeric tab selection'
} finally {
  $null=[QAInput]::SetCursorPos($original.x,$original.y)
  if (!$p.HasExited) { $null=$p.CloseMainWindow(); $null=$p.WaitForExit(5000) }
}
