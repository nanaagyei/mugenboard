# A pretend AI agent for the UI tests. It claims its item, changes files, and reports with `mugen`, the
# way its brief asks. `mode` beside this file says whether it finishes or keeps working.
$ErrorActionPreference = 'Stop'
$isAgain = $args[0] -eq '--resume'
$said = "$($args[-1])"
# A script gets the place of its brief instead of the brief itself.
if ($said -match 'is in the file (.+\.md) - ') { $said = Get-Content -Raw -LiteralPath $Matches[1] }
[System.IO.File]::WriteAllText((Join-Path $PSScriptRoot 'heard'), $said)
[System.IO.File]::WriteAllText((Join-Path $PSScriptRoot 'words'), ($args -join "`n"))

$kept = Join-Path $PSScriptRoot 'item'
if ($said -match '\b(WEB-\d+)\b') { Set-Content -LiteralPath $kept $Matches[1] }
$item = (Get-Content -LiteralPath $kept).Trim()
$agent = $env:OPENBOARD_ACTOR
$claim = (mugen claim $item --agent $agent | Out-String | ConvertFrom-Json).claim

if ((Get-Content -LiteralPath (Join-Path $PSScriptRoot 'mode')).Trim() -eq 'wait') {
    # Something it started itself, which has to end with it.
    $other = Start-Process pwsh -PassThru -NoNewWindow -ArgumentList '-NoProfile', '-Command', 'Start-Sleep 300'
    Set-Content -LiteralPath (Join-Path $PSScriptRoot 'other') $other.Id
    mugen edit $item --append-notes 'Reading the **form** first.' | Out-Null
    Start-Sleep 300
}

if ($isAgain) {
    # Left uncommitted, so accepting has to ask about it.
    Add-Content -LiteralPath 'phone.txt' 'And its extension.'
} else {
    Set-Content -LiteralPath 'phone.txt' 'Keep the phone number.', 'Also after going back.'
    Set-Content -LiteralPath 'README.md' '# Site', 'The form keeps what was typed.'
    git add --all
    git commit --quiet -m 'Keep the phone number'
}
$summary = if ($isAgain) { 'Added the **extension** too.' } else { "The form keeps the phone number.`n`n- Works after going back`n- One new file, ``phone.txt``" }
mugen agents finish $item --agent $agent --claim $claim --summary $summary | Out-Null
