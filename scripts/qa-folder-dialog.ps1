param([int]$BrowserPid,[string]$Action,[string]$Destination)
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Collections.Generic;
public static class TestDialog {
 [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
 [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr hwnd);
 [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr hwnd);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,StringBuilder name,int max);
 delegate bool EnumProc(IntPtr hwnd,IntPtr data);
 [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr hwnd,EnumProc cb,IntPtr data);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr hwnd,uint msg,IntPtr wp,string lp,uint flags,uint timeout,out IntPtr result);
 public static string DescribeControls(IntPtr parent) {
   var list=new List<string>();
   EnumChildWindows(parent,(h,d)=>{
      var name=new StringBuilder(128);GetClassName(h,name,128);
      if(name.ToString().Contains("Edit") || name.ToString().Contains("Combo")) {
         list.Add(name.ToString()+" id="+GetDlgCtrlID(h)+" parent="+GetDlgCtrlID(GetParent(h)));
      }
      return true;
   },IntPtr.Zero);
   return String.Join("; ",list);
 }
 public static IntPtr FindFilenameEdit(IntPtr parent) {
   IntPtr found=IntPtr.Zero;
   EnumChildWindows(parent,(h,d)=>{
      var name=new StringBuilder(128);GetClassName(h,name,128);
      if(name.ToString()=="Edit" && (GetDlgCtrlID(h)==1152 || GetDlgCtrlID(h)==1001 || GetDlgCtrlID(GetParent(h))==1148)){found=h;return false;}
      return true;
   },IntPtr.Zero);
   return found;
 }
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr hwnd,uint msg,IntPtr wParam,IntPtr lParam);
}
"@
$root=[Windows.Automation.AutomationElement]::RootElement
$condition=[Windows.Automation.AndCondition]::new(
  [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty,$BrowserPid),
  [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ClassNameProperty,'#32770')
)
$end=(Get-Date).AddSeconds(20)
do {
  $dialog=$root.FindFirst([Windows.Automation.TreeScope]::Descendants,$condition)
  if($dialog){break}
  Start-Sleep -Milliseconds 100
} while((Get-Date) -lt $end)
if(!$dialog){throw 'Save dialog not found for QA browser'}
if($dialog.Current.Name -ne 'Выберите папку загрузок' -and $dialog.Current.Name -ne 'Сохранить файл'){throw "Unexpected dialog: $($dialog.Current.Name)"}
$hwnd=[IntPtr]$dialog.Current.NativeWindowHandle
Write-Output "Dialog HWND=$hwnd"
if($Action -eq 'cancel'){$command=2}
elseif($Action -eq 'save' -or $Action -eq 'folder'){
  $end=(Get-Date).AddSeconds(10)
  do {
    $edit=[TestDialog]::FindFilenameEdit($hwnd)
    if($edit -ne [IntPtr]::Zero){break}
    Start-Sleep -Milliseconds 100
  } while((Get-Date) -lt $end)
  if($edit -eq [IntPtr]::Zero){Write-Output ([TestDialog]::DescribeControls($hwnd));throw 'Native filename edit unavailable'}
  $result=[IntPtr]::Zero
  if([TestDialog]::SendMessageTimeout($edit,0xC,[IntPtr]::Zero,$Destination,2,3000,[ref]$result) -eq [IntPtr]::Zero){throw 'Filename set timed out'}
  if($result -eq [IntPtr]::Zero){throw 'Filename rejected'}
  $command=1
}else {throw 'Unknown action'}
$btn=[IntPtr]::Zero
if(![TestDialog]::PostMessage($hwnd,0x111,[IntPtr]$command,$btn)){throw 'Dialog command failed'}
if($Action -eq 'folder'){Start-Sleep -Milliseconds 1000; if([TestDialog]::IsWindow($hwnd)){[void][TestDialog]::PostMessage($hwnd,0x111,[IntPtr]1,[IntPtr]::Zero)}}
$end=(Get-Date).AddSeconds(10)
while([TestDialog]::IsWindow($hwnd) -and (Get-Date) -lt $end){Start-Sleep -Milliseconds 100}
if([TestDialog]::IsWindow($hwnd)){throw 'Dialog remained open after command'}
Write-Output "PASS $Action"


