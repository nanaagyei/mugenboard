# What the UI test scripts share. Dot-sourced by them, after their `param` block with $App, $Out, and $WinApp.
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$winappCli = if ($WinApp) {
    (Resolve-Path -LiteralPath $WinApp -ErrorAction Stop).Path
} else {
    (Get-Command winapp -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
}
$exe = Join-Path $App 'Mugen.exe'
$command = Join-Path $App 'bin/mugen.exe'
foreach ($file in $exe, $command) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing published file: $file" }
}
$script:failures = @()
$script:shot = 0

Add-Type -Namespace OpenBoardTests -Name Window -MemberDefinition @'
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool ShowWindowAsync(System.IntPtr window, int command);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, System.UIntPtr dwExtraInfo);
    [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
    public static extern System.IntPtr FindWindow(string kind, string title);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool IsIconic(System.IntPtr window);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool IsWindowVisible(System.IntPtr window);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool PostMessage(System.IntPtr window, uint message, System.IntPtr wParam, System.IntPtr lParam);
    [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
    public static extern uint RegisterWindowMessage(string name);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool GetWindowRect(System.IntPtr window, [System.Runtime.InteropServices.Out] int[] edges);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool RegisterHotKey(System.IntPtr window, int id, uint modifiers, uint key);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool UnregisterHotKey(System.IntPtr window, int id);
'@

function Invoke-WinApp {
    $ErrorActionPreference = 'Continue'
    $output = & $winappCli @args 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "winapp $($args -join ' ') failed:`n$output" }
    return $output
}

function Ui([string] $verb) { Invoke-WinApp ui $verb @args --app $script:appId }
function Wait([string] $selector, [int] $timeout = 10000) { Ui wait-for $selector --timeout $timeout | Out-Null }
function Gone([string] $selector, [int] $timeout = 10000) { Ui wait-for $selector --gone --timeout $timeout | Out-Null }
# A board that reloads puts new parts in place of the old: nothing was pressed, so press again.
function Press-Ui([string] $verb, [string] $selector) {
    try { Ui $verb $selector @args | Out-Null } catch {
        if ($_.Exception.Message -notmatch 'no longer accessible') { throw }
        Start-Sleep -Milliseconds 500
        Ui $verb $selector @args | Out-Null
    }
}
function Click([string] $selector) { Press-Ui click $selector }
function Invoke-Ui([string] $selector) { Press-Ui invoke $selector @args }
# The same reload closes a menu that has just opened.
function Open-Menu([string] $button, [string] $item) {
    Invoke-Ui $button
    try { Wait $item 3000 } catch {
        Invoke-Ui $button
        Wait $item
    }
}
# Opens a menu and picks from it. The board may reload in between, which closes the menu: then once more.
function Pick([string] $button, [string] $item) {
    Open-Menu $button $item
    try { Invoke-Ui $item } catch {
        Open-Menu $button $item
        Invoke-Ui $item
    }
}
function Keys([string] $keys) { Ui focus | Out-Null; Ui send-keys $keys --via send-input | Out-Null; Start-Sleep -Milliseconds 400 }
# Presses keys together, for whichever window is in front.
function Press([byte[]] $keys) {
    foreach ($key in $keys) { [OpenBoardTests.Window]::keybd_event($key, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40 }
    [array]::Reverse($keys)
    foreach ($key in $keys) { [OpenBoardTests.Window]::keybd_event($key, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40 }
}
function Test-Window([string] $title) { [OpenBoardTests.Window]::FindWindow([NullString]::Value, $title) -ne [IntPtr]::Zero }
function Set-UiValue([string] $selector, [string] $text) { Ui set-value $selector $text | Out-Null }
# Types into a field that saves when it loses focus.
function Set-Field([string] $selector, [string] $text) {
    Ui scroll-into-view $selector | Out-Null
    Ui focus $selector | Out-Null
    Set-UiValue $selector $text
    Ui focus 'settings-search' | Out-Null
    Start-Sleep -Milliseconds 300
}
function ShiftClick([string] $selector, [switch] $RightShift, [switch] $HoverFirst) {
    $vk = if ($RightShift) { [byte]0xA1 } else { [byte]0xA0 }
    $scan = if ($RightShift) { [byte]0x36 } else { [byte]0x2A }
    $flags = if ($RightShift) { [uint32]1 } else { [uint32]0 }
    Ui focus | Out-Null
    if ($HoverFirst) { Ui hover $selector | Out-Null; Start-Sleep -Milliseconds 120 }
    [OpenBoardTests.Window]::keybd_event($vk, $scan, $flags, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 120
    try {
        Click $selector
    } finally {
        [OpenBoardTests.Window]::keybd_event($vk, $scan, ($flags -bor 2), [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 120
    }
}

function Shot([string] $name, [switch] $Screen) {
    $script:shot++
    $file = Join-Path $Out ('{0}-{1:d2}-{2}.png' -f $script:theme, $script:shot, $name)
    Start-Sleep -Milliseconds 700
    if ($Screen -and $script:window) {
        Ui screenshot --window $script:window --capture-screen --output $file | Out-Null
    } else {
        Ui screenshot --output $file | Out-Null
    }
}

# The whole screen, for what isn't in a window of the app.
function Save-Screen([string] $picture) {
    Add-Type -AssemblyName System.Drawing, System.Windows.Forms
    $size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = [System.Drawing.Bitmap]::new($size.Width, $size.Height)
    [System.Drawing.Graphics]::FromImage($image).CopyFromScreen($size.Location, [System.Drawing.Point]::Empty, $size.Size)
    $image.Save($picture)
}
function Shot-Screen([string] $name) {
    $script:shot++
    Start-Sleep -Milliseconds 700
    Save-Screen (Join-Path $Out ('{0}-{1:d2}-{2}.png' -f $script:theme, $script:shot, $name))
}

function Agent {
    $output = & $command --store $script:store @args 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "openboard $($args -join ' ') failed:`n$output" }
    return $output | ConvertFrom-Json
}

function Invoke-Git {
    $ErrorActionPreference = 'Continue'
    $output = & git @args 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "git $($args -join ' ') failed:`n$output" }
}

# Polls until $body answers something true.
function Until([string] $what, [scriptblock] $body, [int] $seconds = 20) {
    foreach ($try in 1..($seconds * 2)) {
        $found = try { & $body } catch { $null }
        if ($found) { return $found }
        Start-Sleep -Milliseconds 500
    }
    throw "Waited for: $what"
}

# What Windows knows about a failed step that the app's own log doesn't: crashes, windows of other
# programs, and what is left of an agent's start.
function Show-Traces([string] $picture) {
    $since = (Get-Date).AddMinutes(-3)
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Level = 1, 2; StartTime = $since } -ErrorAction SilentlyContinue |
        Where-Object Message -Match 'mugen|openboard|WindowsTerminal' | Select-Object -First 3 |
        ForEach-Object { Write-Host "--- $($_.ProviderName)`n$($_.Message)" }
    $programs = Get-Process mugen, openboard, wt, WindowsTerminal, OpenConsole -ErrorAction SilentlyContinue
    Write-Host "--- running: $(($programs | ForEach-Object { "$($_.Name) $($_.Id)" }) -join ', ')"
    $runs = Join-Path (Split-Path $script:store) 'AgentRuns'
    if (Test-Path $runs) { Write-Host "--- AgentRuns: $((Get-ChildItem -Recurse -Name $runs) -join ', ')" }
    Save-Screen $picture
}

function Step([string] $name, [scriptblock] $body) {
    try {
        & $body
        Write-Host "PASS $script:theme $name"
    } catch {
        Write-Host "FAIL $script:theme $name`n$($_.Exception.Message)"
        $script:failures += "$script:theme $name"
        $log = Join-Path (Split-Path $script:store) 'app.log'
        if (Test-Path $log) { Write-Host "--- app.log ---"; Get-Content $log -Tail 30 | Write-Host }
        $picture = Join-Path $Out ("{0}-fail-{1}" -f $script:theme, ($name -replace '\W', '-'))
        try { Ui screenshot --output "$picture.png" | Out-Null } catch { }
        try { Show-Traces "$picture-screen.png" } catch { Write-Host "No traces: $($_.Exception.Message)" }
        try { Keys 'esc'; Keys 'esc' } catch { }
    }
}
