# The agents' screens, with the pretend agent in ../agents: a script (.cmd) in the light run, and a
# program (.exe) that gets the whole brief as one argument in the dark one.
param(
    [Parameter(Mandatory)] [string] $App,
    [Parameter(Mandatory)] [string] $Out,
    [string] $WinApp
)
. (Join-Path $PSScriptRoot 'common.ps1')

# The item's newest run, once it is in this state.
function Wait-Run([string] $id, [string] $state, [int] $seconds = 60) {
    return Until "$id to be $state" {
        $run = @(Agent agents runs $id)[0]
        if ($run.state -eq $state) { $run }
    } $seconds
}

# Start can be pressed once the brief for what is chosen is there; until then this fails and tries again.
function Start-Shown {
    Until 'Start' { Invoke-Ui 'PrimaryButton'; $true } | Out-Null
    try { Gone 'start-agent-brief' 30000 } catch {
        $problem = try { Ui get-property 'agent-problem' --property Name } catch { 'nothing' }
        throw "The agent did not start. The dialog says: $problem"
    }
}

foreach ($theme in 'light', 'dark') {
    $script:theme = $theme
    $script:shot = 0
    $script:third = $script:fourth = $null
    $folder = Join-Path $env:TEMP "mugen agents $theme $([Guid]::NewGuid().ToString('N'))"
    $site = Join-Path $folder 'site'
    New-Item -ItemType Directory -Force -Path $site | Out-Null
    $script:store = Join-Path $folder 'OpenBoard.sqlite'
    $fake = Join-Path $folder 'fake agent'
    Copy-Item -Recurse (Join-Path $PSScriptRoot '../agents') $fake
    function Mode([string] $mode) { Set-Content -LiteralPath (Join-Path $fake 'mode') $mode }
    function Heard([string] $file = 'heard') { Get-Content -Raw -LiteralPath (Join-Path $fake $file) }
    Mode 'finish'

    Invoke-Git -C $site init --quiet --initial-branch=main
    Invoke-Git -C $site config user.name Test
    Invoke-Git -C $site config user.email test@example.invalid
    Set-Content -LiteralPath (Join-Path $site 'README.md') '# Site', 'The form forgets.'
    Invoke-Git -C $site add --all
    Invoke-Git -C $site commit --quiet -m Start

    $env:APP_STORE = $script:store
    $env:APP_SEED = '1'
    $env:APP_SET = "appearance=$theme,launchPage=home"
    $process = Start-Process -FilePath $exe -PassThru
    $script:appId = "$($process.Id)"
    try {
        Wait 'home-greeting' 30000
        $process.Refresh()
        [OpenBoardTests.Window]::ShowWindowAsync($process.MainWindowHandle, 3) | Out-Null
        Agent repository WEB $site | Out-Null
        $title = 'Keep "%PATH%" & the phone number'
        $item = (Agent add WEB $title --status todo --priority high --top).id
        $second = (Agent add WEB 'Read the form' --status todo --top).id

        Step 'settings: agents on this computer' {
            Keys 'ctrl+,'
            $script:main = $script:appId
            $script:appId = 'Mugen Settings'
            try {
                Wait 'settings-window' 15000
                Invoke-Ui 'settings-tab-agents'
                Wait 'agent-tool-claude' 30000
                Invoke-Ui 'agents-add'
                Wait 'add-agent-name'
                Shot 'agents-add'
                Set-UiValue 'add-agent-name' 'Fake Agent'
                Set-UiValue 'add-agent-program' (Join-Path $fake 'agent.cmd')
                # It can't resume by an id it was never given.
                Set-UiValue 'add-agent-resume' "again`r{session}`r{brief}"
                Invoke-Ui 'PrimaryButton'
                Wait 'agent-problem'
                Shot 'agents-add-refused'
                Set-UiValue 'add-agent-open' "{session}`r{brief}"
                Invoke-Ui 'PrimaryButton'
                Wait 'agent-tool-fake-agent' 30000
                Shot 'agents-settings'
                # Left open, it would take the shortcuts of the next steps.
                Keys 'esc'
            } finally {
                $script:appId = $script:main
            }
            Gone 'settings-window'
            if ($theme -eq 'dark') {
                $pwsh = (Get-Command pwsh).Source
                $words = '-NoProfile', '-File', (Join-Path $fake 'agent.ps1')
                $open = $words + '{session}', '{brief}' | ForEach-Object { '--open', $_ }
                $resume = $words + 'again', '{session}', '{brief}' | ForEach-Object { '--resume', $_ }
                Agent agents add fake-agent $pwsh --title 'Fake Agent' @open @resume | Out-Null
            }
            Agent agents default fake-agent | Out-Null
        }

        # Without the agent every step below would only wait and fail.
        if ($script:failures -contains "$theme settings: agents on this computer") { continue }

        Step 'project settings: checks' {
            Invoke-Ui 'spacebar-project-WEB'
            Keys 'ctrl+2'
            Wait 'board'
            Keys 'ctrl+alt+,'
            Wait 'project-agent'
            Ui scroll-into-view 'project-agent-checks' | Out-Null
            Set-UiValue 'project-agent-lines' 'Use plain words.'
            Set-UiValue 'project-agent-checks' "git --version`rgit log -1 --format=%s"
            Shot 'agents-project'
            Keys 'esc'
            Gone 'project-agent'
            # Plain text, not JSON.
            $checks = & $command --store $script:store agents checks WEB | Out-String
            if ($checks -notmatch 'git --version' -or $checks -notmatch 'format=%s') { throw "The checks are $checks" }
        }

        Step 'start with agent' {
            Invoke-Ui "card-$item"
            Wait 'panel-start-agent'
            Keys 'ctrl+shift+b'
            Wait 'start-agent-brief'
            Until 'the brief' { (Ui get-property 'start-agent-brief' --property Name) -match 'Use plain words' } | Out-Null
            Shot 'agents-start'
            Start-Shown
            $script:run = Wait-Run $item 'review'
            $heard = Heard
            if (-not $heard.Contains($title)) { throw "The agent heard: $heard" }
            if (-not $heard.Contains('Use plain words.')) { throw 'The project''s own lines are missing' }
            $isScript = $theme -eq 'light'
            if ($isScript -eq (Heard 'words').Contains($title)) { throw "The agent got these words: $(Heard 'words')" }
            # It goes when the agent's program has ended, a moment after the agent said it's finished.
            Until 'the file with the brief to go' { -not (Get-ChildItem -LiteralPath (Join-Path $folder 'AgentRuns') -Filter '*.md') } | Out-Null
        }

        Step 'the board, the page, and the runs of an item' {
            Until 'the checks' { @(Agent agents runs $item)[0].checks -eq 'passed' } 30 | Out-Null
            Wait 'agent-run-chip'
            Shot 'agents-board'
            Keys 'ctrl+shift+j'
            Wait 'agents-title'
            Wait 'agents-waiting'
            Wait 'sidebar-agents-waiting'
            Shot 'agents-page'
            Invoke-Ui "agent-run-$item"
            Wait 'panel-runs'
            Wait 'agent-run-files'
            Shot 'agents-runs'
        }

        Step 'review and ask for changes' {
            Keys 'ctrl+shift+y'
            Wait 'review-files' 20000
            Wait 'review-lines'
            if ((Ui get-property 'review-check-0' --property Name) -notmatch 'Passed') { throw 'The first check has not passed' }
            Shot 'agents-review'
            Invoke-Ui 'SecondaryButton'
            Wait 'review-comment'
            Set-UiValue 'review-comment' 'Say "extension" too, 100% of the time.'
            Shot 'agents-ask'
            Invoke-Ui 'PrimaryButton'
            Gone 'review-files' 60000
            Until 'the comment to arrive' { (Heard).Contains('Say "extension" too, 100% of the time.') } 60 | Out-Null
            Until 'the second summary' { (Wait-Run $item 'review').summary -match 'extension' } 30 | Out-Null
        }

        Step 'accept, with a commit' {
            Until 'the review to be offered again' {
                Keys 'ctrl+shift+y'
                Wait 'review-files' 5000
                $true
            } | Out-Null
            Shot 'agents-review-again'
            Invoke-Ui 'PrimaryButton'
            Wait 'review-message'
            Shot 'agents-commit'
            Invoke-Ui 'PrimaryButton'
            Gone 'review-files' 30000
            if ((Agent show $item).status -ne 'done') { throw 'The item is not done' }
            $count = & git -C $site rev-list --count "main..$($script:run.branch)"
            if ($count -ne 2) { throw "There are $count commits on the branch instead of 2" }
        }

        Step 'stop ends what the agent started' {
            Mode 'wait'
            Invoke-Ui "card-$second"
            Ui wait-for 'panel-id' --value $second --timeout 10000 | Out-Null
            Keys 'ctrl+shift+b'
            Wait 'start-agent-brief'
            Start-Shown
            Wait-Run $second 'working' | Out-Null
            $other = [int](Until 'what it started' { Heard 'other' })
            Get-Process -Id $other | Out-Null
            Keys 'ctrl+shift+j'
            Wait 'agents-working'
            Shot 'agents-working'
            Invoke-Ui 'agent-stop'
            Wait 'confirmation'
            Shot 'agents-stop'
            Invoke-Ui 'PrimaryButton'
            Wait-Run $second 'stopped' | Out-Null
            Until 'the other program to end' { -not (Get-Process -Id $other -ErrorAction SilentlyContinue) } | Out-Null
            if ((Agent show $second).agent_session -in 'working', 'blocked') { throw 'The item is still held' }
        }

        Step 'resume, then discard' {
            Mode 'finish'
            Until 'Resume' { Wait 'agent-resume' 2000; $true } | Out-Null
            $script:run = @(Agent agents runs $second)[0]
            Invoke-Ui "agent-run-$second"
            Wait 'panel-runs'
            Invoke-Ui 'agent-resume'
            Wait-Run $second 'review' | Out-Null
            Wait 'agent-review'
            # The panel draws the run anew when its checks start and end.
            Until 'Review' { Invoke-Ui 'agent-review'; $true } | Out-Null
            Wait 'review-lines' 20000
            Until 'Discard' { Invoke-Ui 'review-discard'; $true } | Out-Null
            Wait 'review-discard-confirm'
            Shot 'agents-discard' -Screen
            Invoke-Ui 'review-discard-confirm'
            Gone 'review-discard' 30000
            if (Test-Path -LiteralPath $script:run.folder) { throw 'The folder is still there' }
            Invoke-Git -C $site rev-parse --verify --quiet "refs/heads/$($script:run.branch)"
            Shot 'agents-discarded'
        }

        Step 'line up a module' {
            Agent module-add WEB 'Night work' | Out-Null
            $script:third = (Agent add WEB 'Keep the address' --notes 'Of the last visit.' --status todo --module 'Night work').id
            $script:fourth = (Agent add WEB 'Fill in the address' --status todo --module 'Night work').id
            Agent link $script:third blocks $script:fourth | Out-Null
            Invoke-Ui 'spacebar-project-WEB'
            Keys 'ctrl+3'
            Wait 'modules-page'
            Until 'the module' { Invoke-Ui 'module-more-Night work'; $true } | Out-Null
            Wait 'module-menu-queue'
            Invoke-Ui 'module-menu-queue'
            Wait 'queue-which'
            Until 'the brief' { (Ui get-property 'queue-brief' --property Name) -match 'Of the last visit' } | Out-Null
            Shot 'queue-add'
            Until 'Add to Queue' { Invoke-Ui 'PrimaryButton'; $true } | Out-Null
            Gone 'queue-brief'
            Wait 'queue-go'
            Shot 'queue-paused'
            Invoke-Ui 'queue-limits'
            Wait 'queue-limit-minutes'
            Shot 'queue-limits'
            Invoke-Ui 'PrimaryButton'
            Gone 'queue-limit-minutes'
            Wait 'agents-usage'
            Keys 'ctrl+shift+l'
            Wait 'usage-limit-tokens'
            Shot 'usage-limits'
            Invoke-Ui 'PrimaryButton'
            Gone 'usage-limit-tokens'
            Ui scroll-into-view 'usage-status' | Out-Null
            Shot 'usage-week'
            Invoke-Ui "queue-menu-$($script:fourth)"
            Wait 'queue-move-up'
            Invoke-Ui 'queue-move-up'
            Until 'the new order' { @((Agent agents queue).items)[0].task -eq $script:fourth } | Out-Null
        }

        Step 'the queue works, and Stop All ends it' {
            Mode 'wait'
            Remove-Item -LiteralPath (Join-Path $fake 'other') -ErrorAction SilentlyContinue
            Invoke-Ui 'queue-go'
            # The first one waits for the second, which blocks it.
            Wait-Run $script:third 'working' | Out-Null
            $other = [int](Until 'what it started' { Heard 'other' })
            Wait 'queue-pause'
            Wait 'sidebar-stop-all'
            Shot 'queue-going'
            Keys 'ctrl+s'
            Wait 'page-stop-all'
            Shot 'queue-without-sidebar'
            Invoke-Ui 'page-stop-all'
            Wait-Run $script:third 'stopped' | Out-Null
            Until 'the other program to end' { -not (Get-Process -Id $other -ErrorAction SilentlyContinue) } | Out-Null
            Gone 'page-stop-all'
            Keys 'ctrl+s'
            Wait 'queue-go'
            Shot 'queue-stopped'
        }

        Step 'the task changed while the agent worked' {
            Mode 'finish'
            Invoke-Ui "queue-menu-$($script:third)"
            Wait 'queue-add-again'
            Invoke-Ui 'queue-add-again'
            Until 'Add to Queue' { Invoke-Ui 'PrimaryButton'; $true } | Out-Null
            Gone 'queue-brief'
            Invoke-Ui 'queue-go'
            Wait-Run $script:third 'review' | Out-Null
            Agent edit $script:third --notes 'Of the visit before the last.' | Out-Null
            Wait "queue-review-$($script:third)" 60000
            Until 'the review' { Invoke-Ui "queue-review-$($script:third)"; $true } | Out-Null
            Wait 'review-task-changes' 20000
            Shot 'queue-review-changed'
            Until 'Ask for Changes' { Invoke-Ui 'SecondaryButton'; $true } | Out-Null
            Wait 'review-comment'
            Shot 'queue-ask'
            Invoke-Ui 'PrimaryButton'
            Gone 'review-files' 60000
            Until 'the change to arrive' { (Heard).Contains('New: Of the visit before the last.') } 60 | Out-Null
            Wait-Run $script:third 'review' | Out-Null
        }
    } finally {
        foreach ($id in @($item, $second, $script:third, $script:fourth) -ne $null) {
            # Whatever a failed step left open.
            foreach ($run in @(try { Agent agents runs $id } catch { })) { if ($run.is_running) { Write-Host "Still running: $id" } }
        }
        if (Test-Path -LiteralPath (Join-Path $fake 'other')) { Stop-Process -Id ([int](Heard 'other')) -Force -ErrorAction SilentlyContinue }
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 1
    }
}

if ($script:failures.Count -gt 0) {
    Write-Host "`n$($script:failures.Count) step(s) failed:`n  $($script:failures -join "`n  ")"
    exit 1
}
Write-Host "`nAll agent steps passed."
