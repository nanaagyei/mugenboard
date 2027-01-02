# The GitHub screens, against the pretend GitHub in ../github. Only a debug build of the core talks to
# it, so $App is a copy of the published app with that core in it.
param(
    [Parameter(Mandatory)] [string] $App,
    [Parameter(Mandatory)] [string] $Out,
    [string] $WinApp
)
. (Join-Path $PSScriptRoot 'common.ps1')

$port = 18475
$env:OPENBOARD_GITHUB = "http://127.0.0.1:$port"
# The sign-in stays beside the test's store, not in this computer's Credential Manager.
$env:OPENBOARD_SECRETS = 'file'
# A release has a version to compare; a build from source doesn't.
$env:OPENBOARD_PRETEND_VERSION = '0.3.0'

foreach ($theme in 'light', 'dark') {
    $script:theme = $theme
    $script:shot = 0
    # A space in every path: the store's, the repository's, and that of the folders made beside it.
    $folder = Join-Path $env:TEMP "mugen github $theme $([Guid]::NewGuid().ToString('N'))"
    $site = Join-Path $folder 'site'
    New-Item -ItemType Directory -Force -Path $site | Out-Null
    $script:store = Join-Path $folder 'OpenBoard.sqlite'
    function Mode([string] $mode) { Set-Content -LiteralPath (Join-Path $folder 'mode') $mode }
    Mode 'expired'
    $server = Start-Process -FilePath 'python' -PassThru -WindowStyle Hidden `
        -ArgumentList "`"$(Join-Path $PSScriptRoot '../github/server.py')`" $port `"$folder`""

    Invoke-Git -C $site init --quiet --initial-branch=main
    Invoke-Git -C $site -c user.name=Test -c user.email=test@example.invalid commit --quiet --allow-empty -m Start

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

        Step 'tell about a new version' {
            Wait 'updates-yes'
            Shot 'updates-question'
            Invoke-Ui 'updates-yes'
            Wait 'updates-title'
            Invoke-Ui 'updates-whats-new'
            Wait 'release-notes'
            Shot 'updates-whats-new' -Screen
            Keys 'esc'
            Gone 'release-notes'
            Keys 'ctrl+,'
            $script:main = $script:appId
            $script:appId = 'Mugen Settings'
            try {
                Wait 'settings-window' 15000
                Invoke-Ui 'settings-tab-general'
                Wait 'updates-line'
                Ui scroll-into-view 'updates-check' | Out-Null
                Shot 'updates-settings'
                Keys 'esc'
            } finally {
                $script:appId = $script:main
            }
            if (-not (Agent updates).daily_check) { throw 'The answer was not kept' }
            Invoke-Ui 'updates-hide'
            Gone 'updates-title'
        }

        Step 'connect GitHub' {
            Invoke-Ui 'spacebar-project-WEB'
            Keys 'ctrl+2'
            Wait 'board'
            Keys 'ctrl+alt+g'
            Wait 'github-dialog'
            Wait 'github-use-gh'
            Shot 'github-connect'
            Invoke-Ui 'github-connect'
            Wait 'github-problem'
            Shot 'github-code-expired'
            Mode 'pending'
            Invoke-Ui 'github-connect'
            Wait 'github-code'
            if ((Ui get-property 'github-code' --property Name) -notmatch 'WDJB-MJHT') { throw 'The code is not shown' }
            Shot 'github-code'
            Mode 'empty'
            Wait 'github-again' 20000
            Shot 'github-no-repositories'
        }

        Step 'choose a repository' {
            Mode 'ok'
            Invoke-Ui 'github-again'
            Wait 'github-repositories'
            Shot 'github-repositories'
            Set-UiValue 'github-repository-search' 'clinic'
            Gone 'github-repository-ama/site'
            Set-UiValue 'github-repository-search' 'site'
            Wait 'github-repository-ama/site'
            Click 'github-repository-ama/site'
            Invoke-Ui 'PrimaryButton'
            # A repository that was just linked offers every issue first.
            Wait 'github-adds-new' 20000
            if ((Ui get-property 'PrimaryButton' --property Name) -notmatch 'Add All 8 Issues') { throw 'It does not say how many issues come in' }
            Shot 'github-add-all'
            Invoke-Ui 'github-adds-new'
            Wait 'github-issues'
            if ((Ui get-focused) -match 'CloseButton') { throw 'The focus stayed on Cancel' }
            Shot 'github-issues'
        }

        Step 'import issues' {
            Invoke-Ui 'github-issue-5'
            if ((Ui get-property 'PrimaryButton' --property Name) -notmatch 'Import 7 Issues') { throw 'Unticking an issue is not counted' }
            Invoke-Ui 'PrimaryButton'
            Gone 'github-dialog' 20000
            $links = @(Agent connections --connector github)
            if ($links.Count -ne 7) { throw "$($links.Count) issues were imported instead of 7" }
            $script:first = @(Agent connections --connector github --outside-id 'ama/site#1')[0].id
            Wait "card-$($script:first)"
            Wait 'github-chip'
            Shot 'github-board'
        }

        Step 'add a project from GitHub' {
            Keys 'ctrl+alt+shift+n'
            Wait 'github-repository-ama/handbook' 20000
            Shot 'github-add-project'
            Click 'github-repository-ama/handbook'
            Invoke-Ui 'PrimaryButton'
            Wait 'github-adds-new' 20000
            Invoke-Ui 'CloseButton'
            Gone 'github-dialog'
            if (-not (@(Agent projects) | Where-Object { $_.name -eq 'handbook' })) { throw 'The repository did not become a project' }
            Invoke-Ui 'spacebar-project-WEB'
            Keys 'ctrl+2'
            Wait "card-$($script:first)"
        }

        Step 'start work on an item' {
            Invoke-Ui "card-$($script:first)"
            Wait 'panel-github-issue'
            Wait 'panel-start-work'
            Shot 'github-panel'
            Keys 'ctrl+alt+b'
            Wait 'start-work-branch'
            Shot 'github-start-work'
            Invoke-Ui 'PrimaryButton'
            Gone 'start-work' 30000
            Wait 'panel-branch'
            Wait 'panel-branch-folder'
            $task = Agent show $script:first
            if ($task.status -ne 'doing') { throw "$($script:first) is '$($task.status)' after Start Work" }
            $script:branch = & git -C $site branch --format '%(refname:short)' | Where-Object { $_ -ne 'main' }
            if (-not $script:branch) { throw 'There is no new branch' }
            if (-not (Test-Path -LiteralPath (Join-Path $folder 'site.worktrees'))) { throw 'There is no folder for the branch' }
        }

        Step 'the pull request shows after a sync' {
            $pulls = ConvertTo-Json -Depth 5 -InputObject @(@{
                number = 1001; title = 'Keep the phone number'; body = ''; state = 'open'; draft = $false; merged_at = $null; closed_at = $null
                head = @{ ref = "$($script:branch)"; repo = @{ full_name = 'ama/site' } }
                html_url = 'https://github.com/ama/site/pull/1001'; reviews = @()
                updated_at = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
            })
            [System.IO.File]::WriteAllText((Join-Path $folder 'pulls.json'), $pulls)
            Keys 'ctrl+alt+y'
            Wait 'github-notice-text' 30000
            Shot 'github-synced'
            Invoke-Ui 'CloseButton'
            Gone 'github-notice'
            Wait 'panel-github-pull'
            Shot 'github-pull-request'
        }

        Step 'make an issue of an item' {
            Invoke-Ui 'card-WEB-7'
            Ui wait-for 'panel-id' --value 'WEB-7' --timeout 10000 | Out-Null
            Keys 'ctrl+alt+u'
            Wait 'confirmation'
            Shot 'github-create-issue'
            Invoke-Ui 'PrimaryButton'
            Wait 'panel-github-issue' 20000
            if (@(Agent connections WEB-7).Count -ne 1) { throw 'WEB-7 has no issue' }
            Shot 'github-issue-made'
        }

        Step 'the list shows them too' {
            Invoke-Ui 'panel-close'
            Invoke-Ui 'layout-menu'
            Invoke-Ui 'List' --type MenuItem
            Wait 'list-layout'
            Shot 'github-list'
            Invoke-Ui 'layout-menu'
            Invoke-Ui 'Kanban' --type MenuItem
            Wait 'board'
        }

        Step 'a repository out of reach, and back' {
            Mode 'lost'
            Keys 'ctrl+alt+y'
            Wait 'github-not-syncing' 30000
            # The message over the page goes first; the button stays while the sync fails.
            try { Invoke-Ui 'CloseButton' } catch { }
            Shot 'github-not-syncing'
            Invoke-Ui 'github-not-syncing'
            Wait 'project-github-sync'
            Ui scroll-into-view 'project-github-sync' | Out-Null
            Shot 'github-project-problem'
            Mode 'ok'
            Invoke-Ui 'project-github-sync'
            Until 'the sync to work again' { Ui get-property 'project-github-told' --property Name } | Out-Null
            Ui scroll-into-view 'project-github-sync' | Out-Null
            Shot 'github-project'
            Invoke-Ui 'project-github-import'
            Wait 'github-issues' 20000
            Shot 'github-import-again'
            Keys 'esc'
            Gone 'github-dialog'
        }

        Step 'settings: account and linked projects' {
            Keys 'ctrl+,'
            $script:main = $script:appId
            $script:appId = 'Mugen Settings'
            try {
                Wait 'settings-window' 15000
                Invoke-Ui 'settings-tab-github'
                Wait 'github-account'
                Wait 'github-project-WEB'
                Shot 'github-settings'
                Invoke-Ui 'github-disconnect'
                Wait 'confirmation'
                Shot 'github-disconnect'
                Invoke-Ui 'PrimaryButton'
                Wait 'github-connect'
                Shot 'github-settings-disconnected'
            } finally {
                $script:appId = $script:main
            }
            if (@(Agent connections --connector github).Count -ne 8) { throw 'Disconnecting changed the links' }
        }
    } finally {
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 1
    }
}

if ($script:failures.Count -gt 0) {
    Write-Host "`n$($script:failures.Count) step(s) failed:`n  $($script:failures -join "`n  ")"
    exit 1
}
Write-Host "`nAll GitHub steps passed."
