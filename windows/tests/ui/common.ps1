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
function Click([string] $selector) { Ui click $selector | Out-Null }
function Invoke-Ui([string] $selector) { Ui invoke $selector @args | Out-Null }
function Keys([string] $keys) { Ui focus | Out-Null; Ui send-keys $keys --via send-input | Out-Null; Start-Sleep -Milliseconds 400 }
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

function Step([string] $name, [scriptblock] $body) {
    try {
        & $body
        Write-Host "PASS $script:theme $name"
    } catch {
        Write-Host "FAIL $script:theme $name`n$($_.Exception.Message)"
        $script:failures += "$script:theme $name"
        $log = Join-Path (Split-Path $script:store) 'app.log'
        if (Test-Path $log) { Write-Host "--- app.log ---"; Get-Content $log -Tail 30 | Write-Host }
        try { Ui screenshot --output (Join-Path $Out ("{0}-fail-{1}.png" -f $script:theme, ($name -replace '\W', '-'))) | Out-Null } catch { }
        try { Keys 'esc'; Keys 'esc' } catch { }
    }
}
