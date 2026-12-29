# The people and sharing screens: two boards on this computer, Ama's and Ben's, share a project through a
# local repository, in a light and a dark run. Their keys stay in files beside the boards.
param(
    [Parameter(Mandatory)] [string] $App,
    [Parameter(Mandatory)] [string] $Out,
    [string] $WinApp
)
. (Join-Path $PSScriptRoot 'common.ps1')
$env:OPENBOARD_SECRETS = 'file'

function Named([string] $selector) {
    # The answer has a line about the element too, which differs between windows.
    if ((Ui get-property $selector --property Name | Out-String) -notmatch 'Name: (.+)') { throw "$selector has no name" }
    return $Matches[1].Trim()
}

# Presses the dialog's main button once it can be pressed.
function Press-Main { Until 'the main button' { Invoke-Ui 'PrimaryButton'; $true } | Out-Null }

# From here on, everything goes to this person's window and board.
function As([hashtable] $person) {
    $script:appId = "$($person.process.Id)"
    $script:store = $person.store
}

function Start-Person([string] $name, [string] $seed) {
    $folder = Join-Path $script:folder $name
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $person = @{ store = Join-Path $folder 'OpenBoard.sqlite' }
    $env:APP_STORE = $person.store
    $env:APP_SEED = $seed
    $env:APP_SET = "appearance=$script:theme,launchPage=home"
    $person.process = Start-Process -FilePath $exe -PassThru
    As $person
    # Ended with the others, whatever fails from here on.
    $script:people += $person
    # Someone who starts Mugen for the first time is welcomed.
    Wait $(if ($seed) { 'home-greeting' } else { 'welcome-view' }) 30000
    $person.process.Refresh()
    [OpenBoardTests.Window]::ShowWindowAsync($person.process.MainWindowHandle, 3) | Out-Null
    return $person
}

# Works in the Settings window that is open, then goes back.
function In-Settings([scriptblock] $body) {
    $main = $script:appId
    $script:appId = 'Mugen Settings'
    try {
        Wait 'settings-window' 15000
        Invoke-Ui 'settings-tab-general'
        & $body
        Keys 'esc'
    } finally {
        $script:appId = $main
    }
    Gone 'settings-window'
}

foreach ($theme in 'light', 'dark') {
    $script:theme = $theme
    $script:shot = 0
    $script:folder = Join-Path $env:TEMP "mugen sharing $theme $([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Force -Path $script:folder | Out-Null
    # An address has no spaces.
    $remote = Join-Path $env:TEMP "mugen-remote-$([Guid]::NewGuid().ToString('N')).git"
    Invoke-Git init --quiet --bare $remote
    $script:people = @()
    try {
        $ama = Start-Person 'Ama' '1'
        $item = (Agent add WEB 'Launch the new page' --status todo --top).id

        Step 'settings: your name, and links' {
            Keys 'ctrl+,'
            In-Settings {
                Wait 'setting-your-name'
                Set-Field 'setting-your-name' 'Ama Mensah'
                Until 'the name to be saved' { (Agent me).name -eq 'Ama Mensah' } | Out-Null
                Shot 'people-you'
                $command = 'HKCU:\Software\Classes\mugen\shell\open\command'
                if (Test-Path $command) { throw 'A test run registered the links by itself' }
                Ui scroll-into-view 'setting-opens-links' | Out-Null
                Invoke-Ui 'setting-opens-links'
                Until 'the links to be registered' { (Get-ItemProperty $command).'(default)' -eq "`"$exe`" `"%1`"" } | Out-Null
                Invoke-Ui 'setting-opens-links'
                Until 'the links to be free again' { -not (Test-Path 'HKCU:\Software\Classes\mugen') } | Out-Null
            }
        }

        Step 'people on the board, and an assignee' {
            Invoke-Ui 'spacebar-project-WEB'
            Keys 'ctrl+2'
            Wait 'board'
            Keys 'ctrl+shift+h'
            Wait 'people-new'
            Set-UiValue 'people-new' 'Kofi'
            Invoke-Ui 'people-add'
            Wait 'person-Kofi'
            Shot 'people-dialog'
            Invoke-Ui 'CloseButton'
            Gone 'people-new'
            Invoke-Ui "card-$item"
            Wait 'panel-id'
            Keys 'ctrl+shift+m'
            Until 'the item to be Ama''s' { (Agent show $item --brief).assignee -eq 'Ama Mensah' } | Out-Null
            Wait 'panel-assignee'
            Shot 'people-assigned'
        }

        Step 'my tasks on Home, and the assignee in the form' {
            Keys 'ctrl+o'
            Wait 'sheet-assignee'
            Shot 'people-form'
            Invoke-Ui 'CloseButton'
            Gone 'sheet-assignee'
            Keys 'ctrl+0'
            # It has no due date and isn't in progress, so only My tasks can show it.
            Wait "home-task-$item"
            Shot 'people-my-tasks'
            Invoke-Ui 'spacebar-project-WEB'
            Keys 'ctrl+2'
            Wait 'board'
        }

        Step 'share a project' {
            Keys 'ctrl+shift+s'
            Wait 'share-address'
            Set-UiValue 'share-address' "$remote-gone"
            Press-Main
            Wait 'sharing-problem' 30000
            Shot 'share-problem'
            # The other way: its own fields, and nothing goes out without https.
            Invoke-Ui 'share-way-relay'
            Wait 'share-relay'
            Wait 'share-password'
            Set-UiValue 'share-relay' 'http://relay.example.invalid'
            Set-UiValue 'share-password' 'not-a-real-password'
            Press-Main
            Wait 'sharing-problem' 30000
            if ((Named 'sharing-problem') -notmatch 'https') { throw 'The relay was not refused for its address' }
            Shot 'share-relay'
            Invoke-Ui 'share-way-git'
            Wait 'share-address'
            Set-UiValue 'share-address' $remote
            Press-Main
            Wait 'share-what' 30000
            Wait 'sharing-warning'
            Shot 'share-what'
            Press-Main
            Wait 'share-step-4' 30000
            Shot 'share-done'
            Press-Main
            Wait 'invite-link' 30000
            Shot 'share-invite'
            Set-Clipboard 'nothing'
            Press-Main
            $script:link = Until 'the link on the clipboard' { Get-Clipboard | Where-Object { $_ -like 'mugen://*' } }
        }

        if ($script:failures -contains "$theme share a project") { continue }

        Step 'open the link in the window that is there' {
            $script:ben = Start-Person 'Ben' ''
            $second = Start-Process -FilePath $exe -ArgumentList $script:link -PassThru
            if (-not $second.WaitForExit(20000)) { Stop-Process -Id $second.Id -Force; throw 'The link opened a second window' }
            Wait 'join-project'
            if ((Named 'join-from') -notmatch 'Ama Mensah') { throw "It says $(Named 'join-from')" }
            # Opening it joins nothing.
            if (@(Agent share status).Count -ne 0) { throw 'It joined by itself' }
            Set-UiValue 'join-name' 'Ben'
            Shot 'share-join'
            Press-Main
            Wait 'sharing-code' 30000
            Gone 'welcome-view'
            $script:code = Named 'sharing-code'
            Shot 'share-joining'
        }

        if ($script:failures -contains "$theme open the link in the window that is there") { continue }

        Step 'compare the codes and let them in' {
            As $ama
            Invoke-Ui 'SecondaryButton'
            Wait 'people-request' 60000
            Shot 'share-request'
            Invoke-Ui 'people-let-in'
            Wait 'sharing-code'
            if ((Named 'sharing-code') -ne $script:code) { throw "The codes differ: $(Named 'sharing-code') and $script:code" }
            Shot 'share-let-in'
            Press-Main
            Wait 'person-standing-Ben' 30000
            Shot 'share-people'
            Invoke-Ui 'CloseButton'
            Gone 'people-new'
        }

        Step 'the project arrives' {
            As $script:ben
            Gone 'sharing-code' 60000
            Wait 'sharing-header' 20000
            Wait 'sidebar-people'
            Keys 'ctrl+2'
            Wait "card-$item"
            Shot 'share-arrived'
        }

        Step 'what changed while Ben was away' {
            As $ama
            Agent edit $item --priority high | Out-Null
            $added = (Agent add WEB 'Tell everyone about it').id
            Keys 'ctrl+alt+s'
            Start-Sleep -Seconds 3
            As $script:ben
            Until 'the news to arrive' {
                Keys 'ctrl+alt+s'
                Start-Sleep -Seconds 2
                Ui wait-for 'news-summary' --timeout 1000
            } 60 | Out-Null
            if ((Named 'news-summary') -ne 'Ama Mensah added 1 task and changed 1.') { throw "It says $(Named 'news-summary')" }
            Shot 'news-board'
            Invoke-Ui "card-$added"
            Wait 'panel-id'
            Until 'the opened item to be read' { (Named 'news-summary') -eq 'Ama Mensah changed 1 task.' } | Out-Null
            Invoke-Ui 'news-show'
            Wait 'activity-new'
            Wait 'activity-person'
            Shot 'news-activity'
            Keys 'ctrl+alt+w'
            Gone 'activity-new'
            Wait 'activity-day'
            Shot 'news-read'
            Keys 'ctrl+2'
            Wait "card-$item"
            Gone 'news-summary'
        }

        Step 'a comment that mentions Ben' {
            As $ama
            Agent comment $item 'Can you **read** this, @Ben?' | Out-Null
            Keys 'ctrl+alt+s'
            Start-Sleep -Seconds 3
            As $script:ben
            Until 'the comment to arrive' {
                Keys 'ctrl+alt+s'
                Start-Sleep -Seconds 2
                Ui wait-for 'sidebar-inbox-unread' --timeout 1000
            } 60 | Out-Null
            Keys 'ctrl+alt+n'
            Wait 'inbox-title'
            Shot 'inbox'
            Invoke-Ui "inbox-$item"
            Wait 'comment-who'
            Gone 'sidebar-inbox-unread'
            Shot 'comments'
            Ui set-value 'comment-text' 'Tomorrow morning' | Out-Null
            Until 'the comment to be sent' { Invoke-Ui 'comment-send'; $true } | Out-Null
            Until 'the answer in the board' { @((Agent comments $item)).Count -eq 2 } | Out-Null
            Wait 'comment-more'
            Shot 'comments-answered'
            Keys 'ctrl+alt+n'
            Wait 'inbox-title'
            Shot 'inbox-read'
            Invoke-Ui "inbox-$item"
            Wait 'comment-who'
        }

        Step 'a file Ama attached' {
            As $ama
            $from = Join-Path $env:TEMP "mugen-plan-$PID.txt"
            Set-Content -Path $from -Value 'The plan'
            Agent attach $item $from --name 'Launch plan.txt' | Out-Null
            Agent attach $item $from --name 'Setup.cmd' | Out-Null
            Remove-Item $from
            Keys 'ctrl+alt+s'
            Start-Sleep -Seconds 3
            As $script:ben
            Until 'the files to arrive' {
                Keys 'ctrl+alt+s'
                Start-Sleep -Seconds 2
                $files = @(Agent attachments $item)
                $files.Count -eq 2 -and @($files | Where-Object { -not $_.exists }).Count -eq 0
            } 60 | Out-Null
            $files = @(Agent attachments $item)
            # As it is: the path starts with \\?\, and PowerShell takes a ? for a pattern.
            $plan = [IO.File]::ReadAllText($files[0].path).Trim()
            if ($plan -ne 'The plan') { throw 'It is not the file Ama attached' }
            # A program from someone else is only shown in its folder.
            Wait "panel-attachment-note-$($files[1].id)"
            Shot 'attachments'
        }

        Step 'both changed the title' {
            As $script:ben
            Agent edit $item --title 'Launch the page on Monday' | Out-Null
            As $ama
            Agent edit $item --title 'Launch the page on Friday' | Out-Null
            # Ama's is sent first, so Ben hears that they lost.
            Keys 'ctrl+alt+s'
            Start-Sleep -Seconds 3
            As $script:ben
            Until 'the newest title at Ben''s' {
                Keys 'ctrl+alt+s'
                Start-Sleep -Seconds 2
                (Agent show $item --brief).title -eq 'Launch the page on Friday'
            } 60 | Out-Null
            Invoke-Ui "card-$item"
            Wait 'panel-view-both' 20000
            Shot 'share-clash'
            Keys 'ctrl+alt+v'
            Wait 'both-mine'
            Shot 'share-both'
            Invoke-Ui 'both-use-mine'
            Gone 'both-mine'
            Until 'Ben''s title to be back' { (Agent show $item --brief).title -eq 'Launch the page on Monday' } | Out-Null
            Gone 'panel-view-both'
        }

        Step 'leave' {
            As $script:ben
            Keys 'ctrl+shift+h'
            Wait 'people-leave'
            Invoke-Ui 'people-leave'
            Wait 'leave-detail'
            Shot 'share-leave'
            Invoke-Ui 'SecondaryButton'
            Gone 'leave-detail' 30000
            Until 'the project to be gone' { @(Agent projects | Where-Object key -eq 'WEB').Count -eq 0 } | Out-Null
            As $ama
            if (@(Agent projects | Where-Object key -eq 'WEB').Count -ne 1) { throw 'Ama lost the project' }
        }
    } finally {
        foreach ($person in $script:people) { Stop-Process -Id $person.process.Id -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Seconds 1
    }
}

if ($script:failures.Count -gt 0) {
    Write-Host "`n$($script:failures.Count) step(s) failed:`n  $($script:failures -join "`n  ")"
    exit 1
}
Write-Host "`nAll sharing steps passed."
