# Windows native input tests. Run with pwsh -File after building Altro Browser.exe.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [int]$DebugPort = 38944,
    [int]$HttpPort = 38945,
    [switch]$ImmediateTyping
)
$ErrorActionPreference = 'Stop'
$executablePath = (Resolve-Path -LiteralPath $Executable).Path
if ($DebugPort -eq $HttpPort -or (Get-NetTCPConnection -State Listen -LocalPort $DebugPort,$HttpPort -ErrorAction SilentlyContinue)) {
    throw 'The test requires two unused ports'
}
node -e "if (!require('node:fs').readFileSync(process.argv[1]).includes('ALTRO_QA_PROFILE')) process.exit(1)" $executablePath
if ($LASTEXITCODE) { throw 'The executable lacks isolated profile support' }

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class HotkeyTestInput {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Message {
        public IntPtr Window; public uint Id; public UIntPtr WParam; public IntPtr LParam;
        public uint Time; public Point Position; public uint Private;
    }
    [StructLayout(LayoutKind.Sequential)] struct KeyboardInput {
        public ushort Key, Scan; public uint Flags, Time; public UIntPtr Extra;
    }
    [StructLayout(LayoutKind.Sequential)] struct MouseInput {
        public int X, Y; public uint Data, Flags, Time; public UIntPtr Extra;
    }
    [StructLayout(LayoutKind.Explicit)] struct InputData {
        [FieldOffset(0)] public KeyboardInput Keyboard;
        [FieldOffset(0)] public MouseInput Mouse;
    }
    [StructLayout(LayoutKind.Sequential)] struct Input {
        public uint Type; public InputData Data;
    }
    [DllImport("kernel32")] static extern uint GetCurrentThreadId();
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr window, IntPtr process);
    [DllImport("user32")] static extern bool PeekMessage(out Message message, IntPtr window, uint min, uint max, uint flags);
    [DllImport("user32")] static extern bool AttachThreadInput(uint first, uint second, bool attach);
    [DllImport("user32")] static extern bool BringWindowToTop(IntPtr window);
    [DllImport("user32")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32")] public static extern bool GetCursorPos(out Point point);
    [DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32")] public static extern void mouse_event(uint flags, int x, int y, int data, UIntPtr extra);
    [DllImport("user32")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32")] static extern uint MapVirtualKey(uint key, uint mode);
    [DllImport("user32", SetLastError = true)]
    static extern uint SendInput(uint count, Input[] inputs, int size);
    public static void Activate(IntPtr window) {
        if (GetForegroundWindow() == window || SetForegroundWindow(window)) return;
        PeekMessage(out Message _, IntPtr.Zero, 0, 0, 0);
        var thread = GetCurrentThreadId();
        var foregroundThread = GetWindowThreadProcessId(GetForegroundWindow(), IntPtr.Zero);
        var attached = foregroundThread != 0 && thread != foregroundThread
            && AttachThreadInput(thread, foregroundThread, true);
        try {
            BringWindowToTop(window);
            SetForegroundWindow(window);
        } finally {
            if (attached) AttachThreadInput(thread, foregroundThread, false);
        }
    }
    public static void Key(byte key, bool up) {
        uint flags = up ? 2u : 0u;
        if (key >= 0x21 && key <= 0x28 || key == 0x2E) flags |= 1u;
        keybd_event(key, (byte)MapVirtualKey(key, 0), flags, UIntPtr.Zero);
    }
    public static void Text(string text) {
        var inputs = new Input[text.Length * 2];
        for (int i = 0; i < text.Length; i++) {
            inputs[2 * i].Type = inputs[2 * i + 1].Type = 1;
            inputs[2 * i].Data.Keyboard = new KeyboardInput { Scan = text[i], Flags = 4 };
            inputs[2 * i + 1].Data.Keyboard = new KeyboardInput { Scan = text[i], Flags = 6 };
        }
        if (SendInput((uint)inputs.Length, inputs, Marshal.SizeOf(typeof(Input))) != inputs.Length)
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    }
}
'@

$id = [guid]::NewGuid().ToString('N')
$qaRoot = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP "altro-qa-$id")).FullName
$qaExe = Join-Path $qaRoot 'Altro Browser.exe'
Copy-Item -LiteralPath $executablePath -Destination $qaExe
$ports = "http://127.0.0.1:$HttpPort"
$site = "http://altro-qa.test:$HttpPort"
$otherSite = "http://altro-qa-other.test:$HttpPort"
$serverScript = Join-Path $PSScriptRoot 'qa-webview-server.mjs'
$qaEnvironment = @{
    ALTRO_QA_PROFILE = $id
    WEBVIEW2_USER_DATA_FOLDER = (Join-Path $qaRoot 'wv')
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$DebugPort --host-resolver-rules=" +
        '"MAP altro-qa.test 127.0.0.1, MAP altro-qa-other.test 127.0.0.1"'
}
$originalEnvironment = @{}
$server = $browser = $null
$originalCursor = New-Object HotkeyTestInput+Point
$hasCursor = [HotkeyTestInput]::GetCursorPos([ref]$originalCursor)

function Wait-For([string]$Description, [scriptblock]$Condition) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            $result = & $Condition
            if ($result) { return $result }
        } catch { $lastFailure = $_ }
        Start-Sleep -Milliseconds 80
    } while ($timer.ElapsedMilliseconds -lt 10000)
    if ($lastFailure) { throw "Timed out waiting for $Description. $lastFailure" }
    throw "Timed out waiting for $Description"
}

function Get-Target([string]$UrlPattern) {
    (Invoke-RestMethod "http://127.0.0.1:$DebugPort/json/list" -TimeoutSec 2) |
        Where-Object { $_.url -like $UrlPattern } | Select-Object -First 1
}

function Read-CDP($Target, [string]$Expression) {
    $socket = [Net.WebSockets.ClientWebSocket]::new()
    $deadline = [Threading.CancellationTokenSource]::new(3000)
    try {
        $token = $deadline.Token
        $null = $socket.ConnectAsync([Uri]$Target.webSocketDebuggerUrl, $token).GetAwaiter().GetResult()
        $request = @{
            id = 1; method = 'Runtime.evaluate'
            params = @{ expression = $Expression; returnByValue = $true; awaitPromise = $true }
        } | ConvertTo-Json -Compress
        $bytes = [Text.Encoding]::UTF8.GetBytes($request)
        $null = $socket.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, $token).GetAwaiter().GetResult()
        $buffer = [byte[]]::new(8192)
        do {
            $message = [IO.MemoryStream]::new()
            try {
                do {
                    $response = $socket.ReceiveAsync([ArraySegment[byte]]::new($buffer), $token).GetAwaiter().GetResult()
                    if ($response.MessageType -eq 'Close') { throw 'CDP target closed' }
                    $message.Write($buffer, 0, $response.Count)
                } until ($response.EndOfMessage)
                $reply = [Text.Encoding]::UTF8.GetString($message.ToArray()) | ConvertFrom-Json
            } finally { $message.Dispose() }
        } until ($reply.id -eq 1)
        if ($reply.error) { throw $reply.error.message }
        if ($reply.result.exceptionDetails) {
            throw ($reply.result.exceptionDetails.exception.description ?? $reply.result.exceptionDetails.text)
        }
        $reply.result.result.value
    } finally { $socket.Dispose(); $deadline.Dispose() }
}

function Read-Chrome([string]$Expression) { Read-CDP $chrome $Expression }
function Read-Snapshot { Read-Chrome "window.__TAURI_INTERNALS__.invoke('snapshot')" }
function Assert-SafeFocus {
    if ($windowHandle -eq 0 -or [HotkeyTestInput]::GetForegroundWindow() -ne $windowHandle) {
        throw 'Native input stopped because the isolated QA window lost foreground'
    }
}
function Send-Chord([byte]$Key, [byte[]]$Modifiers = @()) {
    Assert-SafeFocus
    foreach ($modifier in $Modifiers) { [HotkeyTestInput]::Key($modifier, $false) }
    try { [HotkeyTestInput]::Key($Key, $false) } finally {
        [HotkeyTestInput]::Key($Key, $true)
        for ($i = $Modifiers.Length - 1; $i -ge 0; $i--) {
            [HotkeyTestInput]::Key($Modifiers[$i], $true)
        }
    }
}
function Send-Text([string]$Text) {
    Assert-SafeFocus
    [HotkeyTestInput]::Text($Text)
}
function Send-ControlWheel([int]$Delta) {
    Assert-SafeFocus
    [HotkeyTestInput]::Key(17, $false)
    try { [HotkeyTestInput]::mouse_event(2048, 0, 0, $Delta, [UIntPtr]::Zero) }
    finally { [HotkeyTestInput]::Key(17, $true) }
}
function Click-At([int]$X, [int]$Y) {
    Assert-SafeFocus
    $point = New-Object HotkeyTestInput+Point
    $point.X = $X; $point.Y = $Y
    if (![HotkeyTestInput]::ClientToScreen($windowHandle, [ref]$point) -or
        ![HotkeyTestInput]::SetCursorPos($point.X, $point.Y)) { throw 'Cannot move to the test page' }
    Assert-SafeFocus
    [HotkeyTestInput]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [HotkeyTestInput]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
function Close-AddressSuggestions {
    $suggestionsOpen = "document.querySelector('#omnibox')?.getAttribute('aria-expanded') === 'true'"
    if (Read-Chrome "document.hasFocus() && document.activeElement?.id === 'omnibox' && $suggestionsOpen") {
        Send-Chord 27
        $null = Wait-For 'Escape to close address suggestions' { Read-Chrome "!($suggestionsOpen)" }
        Start-Sleep -Milliseconds 100
    }
}
function Focus-Page($Page) {
    Close-AddressSuggestions
    Click-At 180 370
    $null = Wait-For 'page WebView focus' { Read-CDP $Page 'document.hasFocus()' }
}
function Wait-Address {
    $null = Wait-For 'focused address field' { Read-Chrome "document.hasFocus() && document.activeElement?.id === 'omnibox'" }
}
function Open-Address([string]$Url, [bool]$FocusAddress = $true) {
    if ($FocusAddress) { Send-Chord 76 17 }
    Wait-Address
    Send-Chord 65 17
    Send-Text $Url
    Send-Chord 13
    $page = Wait-For $Url { Get-Target $Url }
    $null = Wait-For "complete document at $Url" {
        Read-CDP $page 'document.readyState === "complete" && window.marker === "A"'
    }
    $page
}
function New-TestTab([string]$Url) {
    $before = Read-Snapshot
    Send-Chord 84 17
    if (!$ImmediateTyping) { Wait-Address }
    foreach ($key in 65,66,67) { Send-Chord $key }
    try {
        $null = Wait-For 'one new tab and typing' {
            ((Read-Snapshot).tabs.Count -eq $before.tabs.Count + 1) -and
                (Read-Chrome "document.hasFocus() && document.activeElement?.id === 'omnibox' && /^(abc|фис)$/.test(document.activeElement.value)")
        }
    } catch {
        $actualTabs = (Read-Snapshot).tabs.Count
        $address = Read-Chrome "({focused:document.hasFocus(), field:document.activeElement?.id, value:document.querySelector('#omnibox')?.value})"
        throw "$_ (before $($before.tabs.Count), after $actualTabs, $($address | ConvertTo-Json -Compress))"
    }
    Open-Address $Url $false
}
function Read-Requests([string]$Name) { Invoke-RestMethod "$ports/hotkeys/$Name/log" -TimeoutSec 2 }
function Change-Marker([string]$Name) {
    $null = Invoke-RestMethod "$ports/hotkeys/$Name/marker" -Method Post -TimeoutSec 2
}
function Test-Reload([string]$Name, $Page, [string]$Label, [string]$ExpectedMarker, [int]$NewResourceRequests,
                     [scriptblock]$Keypress) {
    $before = Read-Requests $Name
    $previousDocument = Read-CDP $Page 'performance.timeOrigin'
    & $Keypress
    $null = Wait-For "$Label to load exactly once and display $ExpectedMarker" {
        $now = Read-Requests $Name
        $document = Read-CDP $Page "document.readyState === 'complete' && window.marker === '$ExpectedMarker' && performance.timeOrigin"
        $document -and $document -ne $previousDocument -and $now.documents -eq $before.documents + 1 -and
            $now.resources.Count -eq $before.resources.Count + $NewResourceRequests
    }
    Start-Sleep -Milliseconds 120
    $after = Read-Requests $Name
    if ($after.documents -ne $before.documents + 1 -or $after.resources.Count -ne $before.resources.Count + $NewResourceRequests) {
        throw "$Label generated duplicate or unexpected requests"
    }
    if ($NewResourceRequests -and $after.resources[-1].marker -cne $ExpectedMarker) {
        throw "$Label did not fetch marker $ExpectedMarker"
    }
    if (!(Read-CDP $Page "localStorage.getItem('hotkeys:$Name') === '$Name' && document.cookie.includes('hotkeys_$Name=$Name')")) {
        throw "$Label modified cookies or localStorage"
    }
    Write-Output "PASS $Label, marker $ExpectedMarker, $NewResourceRequests new cached-script requests, cookies and localStorage retained"
}
function Wait-Tab([string]$TabId, [string]$Label) {
    $null = Wait-For "$Label to select tab $TabId" { (Read-Snapshot).activeTabId -eq $TabId }
}

try {
    foreach ($name in $qaEnvironment.Keys) {
        $originalEnvironment[$name] = [Environment]::GetEnvironmentVariable($name)
        [Environment]::SetEnvironmentVariable($name, $qaEnvironment[$name])
    }
    $server = Start-Process node -ArgumentList ('"{0}" "{1}" --http-only --http-port={2}' -f $serverScript, $qaRoot, $HttpPort) -WindowStyle Hidden -PassThru
    $null = Wait-For 'local HTTP fixture' { Read-Requests 'primary' }
    $browser = Start-Process -FilePath $qaExe -PassThru
    $chrome = Wait-For 'CDP chrome' { Get-Target '*://tauri.localhost/*' }
    $identifier = Wait-For 'isolated profile identity' { Read-Chrome "window.__TAURI_INTERNALS__?.invoke('plugin:app|identifier')" }
    if ($identifier -cne "com.altro.altro-qa-$id") { throw "Unexpected profile $identifier" }
    if (Read-Chrome "window.__TAURI_INTERNALS__.invoke('import_sources',{first:true}).then(value=>value!==null)") {
        $null = Wait-For 'first-run dialog' { Read-Chrome "!!document.querySelector('dialog.welcome[open]')" }
        $null = Read-Chrome "document.querySelector('dialog.welcome').dispatchEvent(new Event('cancel',{cancelable:true}))"
        $null = Wait-For 'first-run dialog to close' { Read-Chrome "!document.querySelector('dialog.welcome')" }
    }
    $windowHandle = Wait-For 'isolated application window' {
        $browser.Refresh()
        $browser.MainWindowHandle
    }
    [HotkeyTestInput]::Activate($windowHandle)
    $null = Wait-For 'isolated app in foreground' { [HotkeyTestInput]::GetForegroundWindow() -eq $windowHandle }

    $primary = Open-Address "$site/hotkeys/primary"
    $primaryId = (Read-Snapshot).activeTabId
    Focus-Page $primary
    $other = New-TestTab "$otherSite/hotkeys/other"
    $otherId = (Read-Snapshot).activeTabId
    Focus-Page $other
    $secondary = New-TestTab "$site/hotkeys/secondary"
    $secondaryId = (Read-Snapshot).activeTabId
    foreach ($fixture in @(@{Page=$primary; Name='primary'}, @{Page=$secondary; Name='secondary'}, @{Page=$other; Name='other'})) {
        $fixtureName = $fixture.Name
        $null = Read-CDP $fixture.Page "localStorage.setItem('hotkeys:$fixtureName', '$fixtureName'); document.cookie='hotkeys_$fixtureName=$fixtureName; path=/'"
        if ((Read-Requests $fixtureName).resources.Count -ne 1) { throw "Expected one initial load of $fixtureName script" }
        Change-Marker $fixtureName
    }
    Write-Output 'PASS each Ctrl+T created one tab and accepted native typing'

    Focus-Page $secondary
    Send-Chord 49 17
    Wait-Tab $primaryId 'Ctrl+1'
    Focus-Page $primary
    Send-Chord 34 17
    Wait-Tab $otherId 'Ctrl+PgDn'
    Focus-Page $other
    Send-Chord 33 17
    Wait-Tab $primaryId 'Ctrl+PgUp'
    Send-Chord 76 17
    Wait-Address
    Send-Chord 9 @(17,16)
    Wait-Tab $secondaryId 'Ctrl+Shift+Tab from the address field'
    Focus-Page $secondary
    Send-Chord 9 17
    Wait-Tab $primaryId 'Ctrl+Tab from the page'
    Send-Chord 57 17
    Wait-Tab $secondaryId 'Ctrl+9'
    Send-Chord 49 17
    Wait-Tab $primaryId 'Ctrl+1'
    Write-Output 'PASS cyclic, Page Up/Down and numeric tab shortcuts with page and address focus'

    foreach ($shortcut in @(@{Key=76; Modifiers=@(17); Name='Ctrl+L'}, @{Key=68; Modifiers=@(18); Name='Alt+D'}, @{Key=117; Modifiers=@(); Name='F6'})) {
        Focus-Page $primary
        Send-Chord $shortcut.Key $shortcut.Modifiers
        Wait-Address
        $null = Wait-For "$($shortcut.Name) to select the address" {
            Read-Chrome 'document.activeElement.selectionStart === 0 && document.activeElement.selectionEnd === document.activeElement.value.length'
        }
    }
    Close-AddressSuggestions
    Click-At 180 130
    $null = Wait-For 'focused page input' { Read-CDP $primary "document.hasFocus() && document.activeElement?.id === 'typing'" }
    Send-Text 'original'
    Send-Chord 65 17
    Send-Text 'edited'
    $null = Wait-For 'native page text replacement' { Read-CDP $primary "document.querySelector('#typing').value === 'edited'" }
    if ((Read-Snapshot).activeTabId -ne $primaryId) { throw 'Text editing changed tabs' }
    Write-Output 'PASS address focus and selection with Ctrl+L, Alt+D and F6, plus Ctrl+A editing in the page'

    Focus-Page $primary
    Test-Reload 'primary' $primary 'F5 from the page' 'A' 0 { Send-Chord 116 }
    Send-Chord 76 17
    Wait-Address
    Test-Reload 'primary' $primary 'Ctrl+R from the address field' 'A' 0 { Send-Chord 82 17 }
    Focus-Page $primary
    Test-Reload 'primary' $primary 'Ctrl+F5 from the page' 'B' 1 { Send-Chord 116 17 }
    Send-Chord 57 17
    Wait-Tab $secondaryId 'Ctrl+9'
    Send-Chord 76 17
    Wait-Address
    Test-Reload 'secondary' $secondary 'Ctrl+Shift+R from the address field' 'B' 1 { Send-Chord 82 @(17,16) }

    $otherState = Read-Requests 'other'
    if ($otherState.documents -ne 1 -or $otherState.resources.Count -ne 1) {
        throw 'Hard reload caused requests from the inactive tab'
    }
    Send-Chord 50 17
    Wait-Tab $otherId 'Ctrl+2'
    if (!(Read-CDP $other "window.marker === 'A' && localStorage.getItem('hotkeys:other') === 'other' && document.cookie.includes('hotkeys_other=other') &&
        fetch('/hotkeys/other.js').then(r=>r.text()).then(text=>text.includes('""A""'))") -or
        (Read-Requests 'other').resources.Count -ne 1) { throw 'Hard reload cleared the other tab resource or site data' }
    Write-Output ('PASS both hard reload shortcuts preserved the inactive tab and its independent cached script. Server log ' +
        ($otherState | ConvertTo-Json -Compress -Depth 4))

    Focus-Page $other
    $baseZoom = Read-CDP $other 'devicePixelRatio'
    $chromeZoom = Read-Chrome 'devicePixelRatio'
    Send-ControlWheel 120
    $null = Wait-For 'Ctrl+wheel zoom in' { (Read-CDP $other 'devicePixelRatio') -gt $baseZoom }
    Send-Chord 48 17
    $null = Wait-For 'Ctrl+0 reset after wheel zoom' { (Read-CDP $other 'devicePixelRatio') -eq $baseZoom }
    Send-Chord 187 17
    $null = Wait-For 'Ctrl+= zoom in' { (Read-CDP $other 'devicePixelRatio') -gt $baseZoom }
    Send-Chord 189 17
    $null = Wait-For 'Ctrl+- zoom out' { (Read-CDP $other 'devicePixelRatio') -eq $baseZoom }
    if ((Read-Chrome 'devicePixelRatio') -ne $chromeZoom) { throw 'Page zoom also changed browser chrome zoom' }
    Write-Output 'PASS Ctrl+wheel, Ctrl+=, Ctrl+- and Ctrl+0 only changed page zoom'

    $normalHeader = Read-Chrome 'document.querySelector("header.chrome").getBoundingClientRect().height'
    $normalViewport = Read-CDP $other 'innerHeight'
    if ($normalHeader -le 0) { throw 'Expected browser chrome to be visible before F11' }
    Send-Chord 122
    $null = Wait-For 'F11 fullscreen and hidden browser chrome' {
        (Read-Chrome "window.__TAURI_INTERNALS__.invoke('plugin:window|is_fullscreen',{label:'main'}).then(on=>on && document.querySelector('header.chrome').getBoundingClientRect().height===0)") -and
            (Read-CDP $other 'Math.abs(innerHeight - screen.height) <= 1')
    }
    Send-Chord 122
    $null = Wait-For 'F11 restore and visible browser chrome' {
        (Read-Chrome "window.__TAURI_INTERNALS__.invoke('plugin:window|is_fullscreen',{label:'main'}).then(on=>!on && document.querySelector('header.chrome').getBoundingClientRect().height === $normalHeader)") -and
            (Read-CDP $other 'innerHeight') -eq $normalViewport
    }
    Write-Output 'PASS F11 enters and exits fullscreen'
    $beforeClose = (Read-Snapshot).tabs.Count
    Focus-Page $other
    Send-Chord 87 17
    $null = Wait-For 'Ctrl+W to close exactly the selected tab' {
        $current = Read-Snapshot
        $current.tabs.Count -eq $beforeClose - 1 -and !$current.tabs.Where({ $_.id -eq $otherId }).Count
    }
    Send-Chord 84 @(17,16)
    $null = Wait-For 'Ctrl+Shift+T to reopen the last closed tab' {
        $current = Read-Snapshot
        $current.tabs.Count -eq $beforeClose -and $current.tabs.Where({ $_.id -eq $current.activeTabId }).url -eq "$otherSite/hotkeys/other"
    }
    Write-Output 'PASS Ctrl+W and Ctrl+Shift+T close and reopen the selected page'
    Send-Chord 49 17
    Wait-Tab $primaryId 'primary'
    Focus-Page $primary
    Send-Chord 68 17
    $null=Wait-For 'bookmark' { (Read-Snapshot).bookmarks.Count -eq 1 }
    Send-Chord 68 17
    $null=Wait-For 'unbookmark' { (Read-Snapshot).bookmarks.Count -eq 0 }
    Write-Output 'PASS Ctrl+D add/remove'
    Send-Chord 70 17
    $null=Wait-For 'find' { Read-Chrome "document.activeElement.matches('.page-find input')" }
    Send-Text 'Click'
    $null=Wait-For 'find match' { Read-Chrome "document.querySelector('.page-find [role=status]').textContent.includes('1 / 1')" }
    Send-Chord 27
    $null=Wait-For 'escape' { Read-Chrome "!document.querySelector('.page-find')" }
    Write-Output 'PASS Ctrl+F and Esc'
    Focus-Page $primary
    Send-Chord 72 17
    $null=Wait-For 'history' { Read-Chrome "!!document.querySelector('.history-page') || document.querySelector('#omnibox').value==='altro://history'" }
    Send-Chord 74 17
    $null=Wait-For 'downloads' { Read-Chrome "document.querySelector('#omnibox').value==='altro://downloads'" }
    Write-Output 'PASS Ctrl+H and Ctrl+J'
    Send-Chord 78 @(17,16)
    $null=Wait-For 'private' {Read-Chrome "!!document.querySelector('.tab.is-active.is-private')"}
    Send-Chord 115 17
    $null=Wait-For 'closed private' {Read-Chrome "!document.querySelector('.tab.is-private')"}
    Write-Output 'PASS Ctrl+Shift+N Ctrl+F4'
    $null = Wait-For 'restored downloads page' { Read-Chrome "document.querySelector('#omnibox').value==='altro://downloads'" }
    Send-Chord 46 @(17,16)
    $null=Wait-For 'data settings' {Read-Chrome "document.activeElement.id === 'clear-site-cache'"}
    Write-Output 'PASS Ctrl+Shift+Delete focus cache settings'
    Send-Chord 87 @(17,16)
    if (!$browser.WaitForExit(6000)) {throw 'Ctrl+Shift+W failed'}
    Write-Output 'PASS Ctrl+Shift+W'
} finally {
    if ($server -and !$server.HasExited) {
        foreach ($test in 'primary', 'secondary', 'other') {
            try { Write-Output ("Server log $test " + (Read-Requests $test | ConvertTo-Json -Compress -Depth 4)) } catch {}
        }
        $server.Kill()
        $server.WaitForExit()
    }
    if ($browser -and !$browser.HasExited) {
        $null = $browser.CloseMainWindow()
        if (!$browser.WaitForExit(3000)) { $browser.Kill(); $browser.WaitForExit() }
    }
    if ($hasCursor) { $null = [HotkeyTestInput]::SetCursorPos($originalCursor.X, $originalCursor.Y) }
    foreach ($name in $originalEnvironment.Keys) { [Environment]::SetEnvironmentVariable($name, $originalEnvironment[$name]) }
    Write-Output "Isolated profile and executable copy at $qaRoot"
}
