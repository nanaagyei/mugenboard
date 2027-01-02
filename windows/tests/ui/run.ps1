param(
    [Parameter(Mandatory)] [string] $App,
    [Parameter(Mandatory)] [string] $Out,
    [string] $WinApp
)
. (Join-Path $PSScriptRoot 'common.ps1')
# S3 Sync is set up and run in the app against the small S3 server of its own test.
$samples = Resolve-Path (Join-Path $PSScriptRoot '../../../samples/connector/s3')
$s3Port = 18473
$s3Server = Start-Process -FilePath 'python' -ArgumentList (Join-Path $samples 'test.py'), '--serve', $s3Port -PassThru -WindowStyle Hidden
# Secrets stay beside the test's store, not in this computer's Credential Manager.
$env:OPENBOARD_SECRETS = 'file'
$env:APP_PICK_FOLDER = "$samples"

# The planning helpers ask a pretend provider on this computer.
$planPort = 18474
$planServer = Start-Process -FilePath 'python' -ArgumentList "`"$(Join-Path $PSScriptRoot '../planning/server.py')`"", $planPort -PassThru -WindowStyle Hidden

foreach ($theme in @('light', 'dark')) {
    $script:theme = $theme
    $script:shot = 0

    $welcomeFolder = Join-Path $env:TEMP "openboard-ui-welcome-$theme-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Force -Path $welcomeFolder | Out-Null
    $script:store = Join-Path $welcomeFolder 'OpenBoard.sqlite'
    $env:APP_STORE = $script:store
    $env:APP_SEED = '0'
    $env:APP_SET = "appearance=$theme"
    $env:APP_PICK_FILE = $null
    $welcomeProcess = Start-Process -FilePath $exe -PassThru
    $script:appId = "$($welcomeProcess.Id)"
    $script:window = $null
    try {
        Step 'first-run welcome and create flow' {
            Wait 'welcome-view' 30000
            Wait 'welcome-create'
            Wait 'welcome-github'
            Wait 'welcome-import'
            Wait 'welcome-skip'
            Start-Sleep -Milliseconds 1300
            Shot 'welcome'
            Invoke-Ui 'welcome-create'
            Wait 'new-project-name'
            Set-UiValue 'new-project-name' 'Discard this draft'
            Set-UiValue 'new-project-key' 'OLD'
            Invoke-Ui 'new-project-cancel'
            Wait 'welcome-view'
            if (@(Agent projects).Count -ne 0) { throw 'cancel wrote a project' }
            Invoke-Ui 'welcome-create'
            Wait 'new-project-name'
            Wait 'home-creating-project'
            if ((Ui get-value 'new-project-name') -match 'Discard this draft' -or (Ui get-value 'new-project-key') -match 'OLD') {
                throw 'Cancelled draft survived reopening'
            }
            Set-UiValue 'new-project-name' 'First Space'
            Set-UiValue 'new-project-key' '1'
            if ((Ui get-property 'new-project-create' --property IsEnabled) -notmatch 'false') { throw 'Invalid key enabled Create' }
            Set-UiValue 'new-project-key' 'FS'
            Wait 'preview-task-id'
            Shot 'first-project-preview'
            Invoke-Ui 'new-project-create'
            Wait 'board'
            Wait 'board-first-task'
            Invoke-Ui 'board-first-task'
            Wait 'new-task-field-To Do'
            Set-UiValue 'new-task-field-To Do' 'Plan the launch'
            Keys 'enter'
            Gone 'board-first-task'
            if (-not (@(Agent tasks FS) | Where-Object { $_.title -eq 'Plan the launch' })) { throw 'First task was not saved' }
            if (-not (@(Agent projects) | Where-Object { $_.name -eq 'First Space' })) { throw 'First Space is not in the store' }
        }
    } finally {
        Stop-Process -Id $welcomeProcess.Id -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 1
    }

    if ($theme -eq 'dark') {
        $skipFolder = Join-Path $env:TEMP "openboard-ui-skip-$([Guid]::NewGuid().ToString('N'))"
        New-Item -ItemType Directory -Force -Path $skipFolder | Out-Null
        $script:store = Join-Path $skipFolder 'OpenBoard.sqlite'
        $env:APP_STORE = $script:store
        $env:APP_SEED = '0'
        $env:APP_SET = "appearance=$theme"
        $skipFirst = Start-Process -FilePath $exe -PassThru
        $script:appId = "$($skipFirst.Id)"
        try {
            Step 'first-run welcome skip persists across relaunch' {
                Wait 'welcome-skip' 30000
                Invoke-Ui 'welcome-skip'
                Wait 'home-new-project'
                Stop-Process -Id $skipFirst.Id -Force -ErrorAction SilentlyContinue
                Start-Sleep -Seconds 1
                $skipSecond = Start-Process -FilePath $exe -PassThru
                $script:appId = "$($skipSecond.Id)"
                try {
                    Wait 'home-new-project' 30000
                } finally {
                    Stop-Process -Id $skipSecond.Id -Force -ErrorAction SilentlyContinue
                    Start-Sleep -Seconds 1
                }
            }
        } finally {
            Stop-Process -Id $skipFirst.Id -Force -ErrorAction SilentlyContinue
        }
    }

    $folder = Join-Path $env:TEMP "openboard-ui-$theme-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $script:store = Join-Path $folder 'OpenBoard.sqlite'
    $env:APP_STORE = $script:store
    $env:APP_SEED = '1'
    $env:APP_SET = "appearance=$theme,launchPage=home"
    $env:APP_PICK_FILE = Join-Path $folder 'export.json'
    $process = Start-Process -FilePath $exe -PassThru
    $script:appId = "$($process.Id)"
    $script:window = $null

    try {
        Wait 'home-greeting' 30000
        Ui wait-for 'Overdue' --type Text --timeout 10000 | Out-Null
        Wait 'home-task-WEB-4'
        $process.Refresh()
        if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
            $script:window = $process.MainWindowHandle.ToInt64().ToString()
            [OpenBoardTests.Window]::ShowWindowAsync($process.MainWindowHandle, 3) | Out-Null
        }
        Shot 'home'
        Write-Host "PASS $theme launch shows Home"
    } catch {
        $log = Join-Path $folder 'app.log'
        if (Test-Path $log) { Get-Content $log -Tail 30 | Write-Host }
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        throw
    }

    Step 'project overview' {
        Invoke-Ui 'spacebar-project-WEB'
        Keys 'ctrl+1'
        Wait 'overview-stats'
        Shot 'overview'
    }

    Step 'sidebar toggle and shortcut' {
        Invoke-Ui 'titlebar-sidebar-toggle'
        Gone 'spacebar-project-WEB'
        if ((Ui get-property 'titlebar-sidebar-toggle' --property Name) -notmatch 'Show sidebar') {
            throw 'The collapsed sidebar should offer Show sidebar'
        }
        Keys 'ctrl+s'
        Wait 'spacebar-project-WEB'
        if ((Ui get-property 'titlebar-sidebar-toggle' --property Name) -notmatch 'Hide sidebar') {
            throw 'The pinned sidebar should offer Hide sidebar'
        }
    }

    Step 'project dependencies' {
        Keys 'ctrl+6'
        Wait 'dependency-canvas'
        Keys 'right'
        Keys 'shift+down'
        Shot 'dependencies'
        Invoke-Ui 'dependency-links'
        Shot 'dependency-links' -Screen
        Keys 'esc'
    }

    Step 'kanban board' {
        Keys 'ctrl+2'
        Wait 'board'
        Wait 'card-WEB-4'
        Shot 'board'
    }

    Step 'task panel details and history' {
        # A time to see in the picture; the day before is over, so it never notifies.
        Agent remind WEB-7 --at 14:00 --day-before | Out-Null
        Invoke-Ui 'card-WEB-7'
        Wait 'task-panel'
        Ui wait-for 'panel-id' --value 'WEB-7' --timeout 10000 | Out-Null
        Wait 'panel-title'
        Wait 'panel-remind-at'
        Wait 'panel-repeat'
        Shot 'task-panel'
        Agent remind WEB-7 --off | Out-Null
        Invoke-Ui 'panel-tab-history'
        Wait 'panel-history'
        Shot 'task-history'
        # Add Subtask goes back to Details, into its field.
        Keys 'ctrl+shift+o'
        Until 'the subtask field has the focus' { (Ui get-property 'panel-new-subtask' --property HasKeyboardFocus) -match 'true' }
        Invoke-Ui 'panel-tab-details'
    }

    Step 'edit the title in the panel' {
        Invoke-Ui 'card-WEB-7'
        Invoke-Ui 'panel-tab-details'
        Ui wait-for 'panel-id' --value 'WEB-7' --timeout 10000 | Out-Null
        Set-UiValue 'panel-title' 'Write the About page, take two'
        Start-Sleep -Seconds 3
        $task = Agent show WEB-7
        if ($task.title -ne 'Write the About page, take two') { throw "title is '$($task.title)'" }
        Invoke-Ui 'panel-close'
        Gone 'task-panel'
    }

    Step 'create a work item with the sheet' {
        Keys 'ctrl+n'
        Wait 'task-sheet'
        Set-UiValue 'sheet-title' 'Made by the UI test'
        Shot 'new-task-sheet' -Screen
        Invoke-Ui 'sheet-repeat'
        Wait 'repeat-daily'
        Shot 'repeat-choices' -Screen
        Invoke-Ui 'repeat-daily'
        Keys 'ctrl+enter'
        Gone 'task-sheet'
        $found = Agent search 'Made by the UI test'
        if (@($found).Count -lt 1) { throw 'the new work item is not in the store' }
    }

    Step 'quick add reads a line and adds it' {
        $script:main = $script:appId
        # With a button in focus, which would take Space for itself.
        Ui focus 'titlebar-sidebar-toggle' | Out-Null
        Press 0x11, 0x10, 0x20
        Until 'the Quick Add window' { Test-Window 'Quick Add' } | Out-Null
        $script:appId = 'Quick Add'
        try {
            Wait 'quick-add-line'
            Set-UiValue 'quick-add-line' 'Cafe menu today #WEB !high tomorrow *Bug *nothing'
            Wait 'quick-add-chip-due'
            Wait 'quick-add-chip-label'
            Wait 'quick-add-unrecognized'
            Shot 'quick-add'
            $edges = [int[]]::new(4)
            [OpenBoardTests.Window]::GetWindowRect([OpenBoardTests.Window]::FindWindow([NullString]::Value, 'Quick Add'), $edges) | Out-Null
            if ($edges[3] - $edges[1] -lt 130) { throw "Quick Add is cut off: $($edges[3] - $edges[1]) high" }
            Invoke-Ui 'quick-add-chip-priority'
            Gone 'quick-add-chip-priority'
            Shot 'quick-add-kept'
            Ui focus 'quick-add-line' | Out-Null
            Press 0x0D
        } finally {
            $script:appId = $script:main
        }
        Until 'the Quick Add window to close' { -not (Test-Window 'Quick Add') } | Out-Null
        Wait 'spacebar-project-WEB'
        $found = @(Agent search 'Cafe menu')
        if ($found.Count -ne 1) { throw "expected one new item, found $($found.Count)" }
        $task = Agent show $found[0].id
        if ($task.title -ne 'Cafe menu today !high *nothing') { throw "title is '$($task.title)'" }
        if ($task.priority -ne 'none' -or @($task.labels) -notcontains 'Bug' -or -not $task.due) { throw "read wrong: $($task | ConvertTo-Json -Depth 3)" }
    }

    Step 'shift-click lane add opens full work item sheet' {
        # Plain click still opens inline entry with repeat entry and Escape close.
        # Use In Progress (1 card, visible even on 1024x768 CI displays) and lane headers at the top.
        Click 'lane-new-task-In Progress'
        Wait 'new-task-field-In Progress'
        Set-UiValue 'new-task-field-In Progress' 'Inline repeat task'
        Keys 'enter'
        Start-Sleep -Milliseconds 500
        Wait 'new-task-field-In Progress'
        Keys 'esc'
        Gone 'new-task-field-In Progress'
        $inlineCreated = @(@(Agent tasks WEB --status 'In Progress') | Where-Object { $_.title -eq 'Inline repeat task' })
        if ($inlineCreated.Count -ne 1) { throw 'inline repeat task was not created in In Progress' }

        # Accessible name on header add button retains the lane name.
        $headerName = Ui get-property 'lane-add-In Progress' --property Name
        if ($headerName -notmatch 'Add a task to In Progress') { throw "unexpected header name: $headerName" }

        # Left Shift-click on footer opens TaskSheet in target lane; Cancel writes nothing.
        $beforeCancel = @(Agent tasks WEB --all).Count
        ShiftClick 'lane-new-task-In Progress' -HoverFirst
        Wait 'task-sheet'
        $statusVal = Ui get-property 'sheet-status' --property Name
        if ($statusVal -notmatch 'In Progress') { throw "expected In Progress in sheet-status, got: $statusVal" }
        $focused = Ui get-focused
        if ($focused -notmatch 'sheet-title|sheettitle') { throw "expected sheet-title focused, got: $focused" }
        Keys 'esc'
        Gone 'task-sheet'
        if (@(Agent tasks WEB --all).Count -ne $beforeCancel) { throw 'canceling TaskSheet wrote a task' }

        # Right Shift-click on header opens TaskSheet with module filter context and creates one task.
        Invoke-Ui 'filter-module'
        Invoke-Ui 'Launch' --type CheckBox
        Keys 'esc'
        ShiftClick 'lane-add-To Do' -RightShift
        Wait 'task-sheet'
        $statusVal = Ui get-property 'sheet-status' --property Name
        if ($statusVal -notmatch 'To Do') { throw "expected To Do in sheet-status, got: $statusVal" }
        $moduleVal = Ui get-property 'sheet-module' --property Name
        if ($moduleVal -notmatch 'Launch') { throw "expected Launch in sheet-module, got: $moduleVal" }
        Set-UiValue 'sheet-title' 'Shift-clicked detail task'
        Shot 'shift-click-task-sheet' -Screen
        Keys 'ctrl+enter'
        Gone 'task-sheet'
        $detailCreated = @(@(Agent tasks WEB --status 'To Do') | Where-Object { $_.title -eq 'Shift-clicked detail task' })
        if ($detailCreated.Count -ne 1) { throw "expected 1 created task in To Do, found $($detailCreated.Count)" }
        if ($detailCreated[0].module -ne 'Launch') { throw "expected Launch module, got '$($detailCreated[0].module)'" }
        Invoke-Ui 'scope-clear'

        # Non-empty inline draft is preserved when Shift-clicking another lane's add button.
        Click 'lane-new-task-In Progress'
        Wait 'new-task-field-In Progress'
        Set-UiValue 'new-task-field-In Progress' 'Preserved inline draft'
        ShiftClick 'lane-add-To Do' -HoverFirst
        Wait 'task-sheet'
        Keys 'esc'
        Gone 'task-sheet'
        $preserved = @(@(Agent tasks WEB --status 'In Progress') | Where-Object { $_.title -eq 'Preserved inline draft' })
        if ($preserved.Count -ne 1) { throw 'non-empty inline draft was not preserved' }

        # Explicit lane menu action works for Backlog and accessibility.
        Invoke-Ui 'lane-menu-Backlog'
        Invoke-Ui 'lane-new-task-details'
        Wait 'task-sheet'
        $statusVal = Ui get-property 'sheet-status' --property Name
        if ($statusVal -notmatch 'Backlog') { throw "expected Backlog in sheet-status, got: $statusVal" }
        Keys 'esc'
        Gone 'task-sheet'

        # Swimlane header Shift-click opens TaskSheet for that lane.
        Invoke-Ui 'display-menu'
        Invoke-Ui 'Swimlanes' --type MenuItem
        Invoke-Ui 'Label' --type MenuItem
        Start-Sleep -Milliseconds 400
        Click 'lane-add-In Progress'
        Wait 'new-task-field-In Progress'
        Keys 'esc'
        Gone 'new-task-field-In Progress'
        ShiftClick 'lane-add-In Progress' -HoverFirst
        Wait 'task-sheet'
        $statusVal = Ui get-property 'sheet-status' --property Name
        if ($statusVal -notmatch 'In Progress') { throw "expected In Progress in swimlane sheet-status, got: $statusVal" }
        Keys 'esc'
        Gone 'task-sheet'
        Invoke-Ui 'display-menu'
        Invoke-Ui 'Swimlanes' --type MenuItem
        Invoke-Ui 'None' --type MenuItem
        Start-Sleep -Milliseconds 400
    }

    Step 'drag a card to another lane' {
        Ui drag 'card-WEB-5' 'lane-In Progress' --dwell-ms 400 | Out-Null
        Start-Sleep -Seconds 1
        $task = Agent show WEB-5
        if ($task.status -ne 'doing') { throw "WEB-5 is '$($task.status)' after the drag" }
        Shot 'board-after-drag'
    }

    Step 'agent changes show in the app' {
        $added = Agent add WEB 'Added by an agent' --status todo --top
        Wait "card-$($added.id)" 5000
    }

    Step 'list layout' {
        Invoke-Ui 'layout-menu'
        Invoke-Ui 'List' --type MenuItem
        Wait 'list-layout'
        Shot 'list'
        $added = Agent add WEB 'Deleted from the list' --status todo --top
        $row = "row-$($added.id)"
        Wait $row 5000
        Click $row
        Wait 'panel-title'
        Keys 'esc'
        Gone 'panel-title'
        Click $row
        Wait 'panel-title'
        Keys 'vk=0x2E' # Delete
        Wait 'confirmation'
        Invoke-Ui 'Delete Task' --type Button
        Gone $row
        Invoke-Ui 'layout-menu'
        Invoke-Ui 'Kanban' --type MenuItem
        Wait 'board'
    }

    Step 'modules and labels' {
        Keys 'ctrl+3'
        Wait 'modules-page'
        Shot 'modules'
        Keys 'ctrl+4'
        Wait 'labels-page'
        Shot 'labels'
    }

    Step 'a label has its own right-click menu' {
        Agent label-add WEB 'Throwaway' | Out-Null
        Wait 'sidebar-label-Throwaway' 5000
        # On 1024x768 CI displays the new label sits below the sidebar fold until scrolled into view.
        Ui scroll-into-view 'sidebar-label-Throwaway' | Out-Null
        Start-Sleep -Milliseconds 150
        Ui click 'sidebar-label-Throwaway' --right | Out-Null
        Wait 'label-menu-delete'
        Shot 'label-menu' -Screen
        Invoke-Ui 'label-menu-delete'
        Wait 'confirmation'
        Shot 'label-delete' -Screen
        Invoke-Ui 'Delete Label' --type Button
        Gone 'sidebar-label-Throwaway'
        $web = @(Agent projects) | Where-Object { $_.key -eq 'WEB' }
        if (-not $web) { throw 'Deleting a label deleted its project' }
    }

    Step 'search palette' {
        Keys 'ctrl+k'
        Wait 'search-palette'
        Ui send-keys 'launch' --via send-input | Out-Null
        Start-Sleep -Milliseconds 600
        Shot 'search'
        Keys 'esc'
        Gone 'search-palette'
        Invoke-Ui 'titlebar-search'
        Wait 'search-field'
        # The palette covers the project title on a short window, so the click would land on the palette.
        Click 'spacebar-project-WEB'
        Gone 'search-palette'
    }

    Step 'theme editor' {
        Keys 'ctrl+shift+t'
        Wait 'theme-intensity'
        Wait 'theme-grain'
        Invoke-Ui 'theme-add'
        Wait 'theme-remove'
        Shot 'theme-editor'
        Keys 'esc'
        Gone 'theme-intensity'
    }

    Step 'icon picker' {
        Keys 'ctrl+alt+i'
        Invoke-Ui 'icon-tab-emoji'
        Wait 'icon-search'
        Shot 'icon-picker' -Screen
        Keys 'esc'
        Gone 'icon-search'
    }

    Step 'project settings' {
        Invoke-Ui 'menu-project'
        Invoke-Ui 'command-project-settings'
        Wait 'project-settings-name'
        Shot 'project-settings' -Screen
        Keys 'esc'
        Gone 'project-settings-name'
    }

    Step 'manage projects' {
        Invoke-Ui 'menu-project'
        Invoke-Ui 'command-manage-projects'
        Wait 'manage-projects'
        Shot 'manage-projects' -Screen
        Invoke-Ui 'Done' --type Button
        Gone 'manage-projects'
    }

    Step 'project list' {
        Keys 'ctrl+p'
        Wait 'project-list-filter'
        Shot 'project-list' -Screen
        Keys 'esc'
        Gone 'project-list-filter'
    }

    Step 'mark done, archive, and restore from the menus' {
        Keys 'ctrl+2'
        Wait 'board'
        Invoke-Ui 'card-WEB-6'
        Wait 'task-panel'
        Invoke-Ui 'menu-task'
        Invoke-Ui 'command-mark-done'
        Start-Sleep -Seconds 1
        if ((Agent show WEB-6).status -ne 'done') { throw 'WEB-6 is not done' }
        Invoke-Ui 'card-WEB-6'
        Wait 'task-panel'
        Invoke-Ui 'menu-task'
        Invoke-Ui 'command-archive-task'
        Gone 'card-WEB-6'
        $archived = Agent tasks WEB --archived
        if (-not (@($archived) | Where-Object { $_.id -eq 'WEB-6' })) { throw 'WEB-6 is not archived' }
        Invoke-Ui 'menu-project'
        Invoke-Ui 'command-archived-items'
        Wait 'archived-items'
        Shot 'archived-items' -Screen
        Invoke-Ui 'archived-restore-WEB-6'
        Keys 'esc'
        Gone 'archived-items'
        Wait 'card-WEB-6'
    }

    Step 'finish an item with open subtasks' {
        $parent = Agent add WEB 'Ship the checkout' --status todo --top
        $part = Agent add WEB 'Write its texts' --status todo --parent $parent.id
        Wait "card-$($parent.id)"
        Invoke-Ui "card-$($parent.id)"
        Ui wait-for 'panel-id' --value $parent.id --timeout 10000 | Out-Null
        Keys 'ctrl+enter'
        Wait 'open-subtasks'
        Shot 'open-subtasks'
        Invoke-Ui 'Cancel' --type Button
        Gone 'open-subtasks'
        if ((Agent show $parent.id).status -ne 'todo') { throw 'Cancel finished the item' }
        # The last part, finished elsewhere: the bar offers the item, and it's done only after a click.
        Agent done $part.id | Out-Null
        Wait 'parts-done-finish'
        Shot 'parts-done'
        if ((Agent show $parent.id).status -ne 'todo') { throw 'The item finished by itself' }
        # The card lists its subtasks, and names the parent on the subtask's own card.
        Invoke-Ui "card-subtasks-$($parent.id)"
        Wait "card-part-$($part.id)"
        Shot 'subtasks-on-card'
        Invoke-Ui "card-subtasks-$($parent.id)"
        Gone "card-part-$($part.id)"
        Agent edit $part.id --status todo | Out-Null
        Wait "card-$($part.id)"
        Gone 'parts-done-finish'
        Keys 'ctrl+alt+d'
        Gone "card-$($part.id)"
        Shot 'subtasks-hidden'
        Keys 'ctrl+alt+d'
        Wait "card-$($part.id)"
        # A checklist line becomes a subtask and leaves the notes.
        Agent edit $parent.id --notes "- [ ] Take a card`n- [ ] Send the receipt" | Out-Null
        Wait 'panel-steps'
        Invoke-Ui 'panel-steps'
        Wait 'step-1'
        Shot 'checklist-steps'
        Invoke-Ui 'step-1'
        Until 'the line is a subtask' { (Agent show $parent.id).notes -eq '- [ ] Send the receipt' }
        $made = (Agent tasks WEB --parent $parent.id) | Where-Object { $_.title -eq 'Take a card' }
        if (-not $made) { throw 'No subtask was made of the checklist line' }
        Agent done $made.id | Out-Null
        Agent done $part.id | Out-Null
        Wait 'parts-done-finish'
        Invoke-Ui 'parts-done-finish'
        Gone 'parts-done-finish'
        Until 'the item is done' { (Agent show $parent.id).status -eq 'done' }
        Agent archive $parent.id | Out-Null
        Agent archive $part.id | Out-Null
        Agent archive $made.id | Out-Null
    }

    Step 'rename a lane' {
        Pick 'lane-menu-Review' 'lane-rename'
        Wait 'rename-lane-name'
        Set-UiValue 'rename-lane-name' 'QA'
        Shot 'rename-lane' -Screen
        Keys 'enter'
        Wait 'lane-QA'
        $lanes = (& $command --store $script:store tasks WEB --status QA 2>&1)
        if ($LASTEXITCODE -ne 0) { throw "QA lane not in the store: $lanes" }
    }

    Step 'filter by priority' {
        Invoke-Ui 'filter-priority'
        Start-Sleep -Milliseconds 400
        Shot 'filter-menu' -Screen
        Invoke-Ui 'filter-priority-urgent'
        Gone 'card-WEB-5'
        Wait 'card-WEB-4'
        Invoke-Ui 'filter-priority-low'
        Wait 'card-WEB-4'
        Wait 'card-WEB-6'
        Keys 'esc'
        Shot 'board-filtered'
        Invoke-Ui 'filter-priority'
        Invoke-Ui 'filter-priority-clear'
        Keys 'esc'
        Wait 'card-WEB-5'
    }

    Step 'saved views' {
        Invoke-Ui 'filter-priority'
        Invoke-Ui 'filter-priority-urgent'
        Keys 'esc'
        Gone 'card-WEB-5'
        Keys 'ctrl+shift+v'
        Wait 'view-editor'
        Set-UiValue 'view-name' 'Most urgent'
        Shot 'save-view' -Screen
        Keys 'enter'
        Gone 'view-editor'
        Wait 'sidebar-view-Most urgent'
        Shot 'view-of-a-project'
        Invoke-Ui 'scope-clear'
        Wait 'card-WEB-5'
        Invoke-Ui 'sidebar-view-Most urgent'
        Gone 'card-WEB-5'
        Wait 'card-WEB-4'
        Invoke-Ui 'scope-clear'
        Agent view-add --all 'Late everywhere' --due late | Out-Null
        Wait 'sidebar-view-Late everywhere'
        Invoke-Ui 'sidebar-view-Late everywhere'
        Wait 'view-title'
        Shot 'view-of-all-projects'
        $views = @(Agent views WEB)
        if ($views.Count -ne 2) { throw "expected 2 views in the store, found $($views.Count)" }
        Agent view-remove WEB 'Most urgent' | Out-Null
        Gone 'sidebar-view-Most urgent'
        Agent view-remove --all 'Late everywhere' | Out-Null
        Gone 'sidebar-view-Late everywhere'
        Keys 'alt+1'
        Keys 'ctrl+2'
        Wait 'card-WEB-5'
    }

    Step 'new module' {
        Invoke-Ui 'menu-project'
        Invoke-Ui 'command-new-module'
        Wait 'module-editor'
        Set-UiValue 'module-name' 'Accessibility'
        Shot 'module-editor' -Screen
        Keys 'enter'
        Gone 'module-editor'
        Keys 'ctrl+3'
        Wait 'module-card-Accessibility'
    }

    Step 'notes render Markdown with a working checklist' {
        Keys 'ctrl+2'
        Invoke-Ui 'card-WEB-7'
        Wait 'panel-notes'
        Shot 'notes-markdown'
        Invoke-Ui 'panel-close'
    }

    Step 'attachments section' {
        Keys 'ctrl+2'
        Invoke-Ui 'card-WEB-7'
        Wait 'panel-attachments'
        Ui scroll-into-view 'panel-attachments' | Out-Null
        Wait 'panel-attachments-empty'
        Ui scroll-into-view 'panel-attachments-empty' | Out-Null
        Shot 'attachments-empty'

        $storeDir = Split-Path $script:store
        $attDir = Join-Path $storeDir 'attachments'
        New-Item -ItemType Directory -Force -Path $attDir | Out-Null
        $pngBytes = [Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAADAAAAAwCAYAAABXAvmHAAAAiklEQVR42u3YMRqAIAyD0dzLlZN5YTdXXZ30s0Ap5R+y503QaNvPa+YIAAAAAAAAAPDIUcprwgK+iveCyLt4a4hGlm+B0OjytQhFKF+DUJTyVsRagN7lLYh1AF7l/yIAAAAAAIAPgJc4AoDfaATA9AdNipMyxVGfYlZJMWylmRZZpwEAAAAAAABDbt/7svrw/soiAAAAAElFTkSuQmCC')
        $pngKey = '11111111111111111111111111111111.png'
        $txtKey = '22222222222222222222222222222222.txt'
        $pdfKey = '33333333333333333333333333333333.pdf'
        [IO.File]::WriteAllBytes((Join-Path $attDir $pngKey), $pngBytes)
        $txtBytes = [Text.Encoding]::UTF8.GetBytes("Quarterly notes sample`n")
        [IO.File]::WriteAllBytes((Join-Path $attDir $txtKey), $txtBytes)

        $exportPath = Join-Path $storeDir 'attachments-seed.json'
        $cliOut = & $command --store $script:store export $exportPath 2>&1 | Out-String
        if ($LASTEXITCODE -ne 0) { throw "export failed: $cliOut" }
        $doc = Get-Content $exportPath -Raw | ConvertFrom-Json
        $webProject = @($doc.projects | Where-Object { $_.key -eq 'WEB' })[0]
        if (-not $webProject) { throw 'could not find WEB project in export' }
        $task7 = @($doc.tasks | Where-Object { $_.project_id -eq $webProject.id -and $_.number -eq 7 })[0]
        if (-not $task7) { throw 'could not find WEB-7 in export' }
        $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        $doc.attachments = @(
            [pscustomobject]@{
                id = 'att-shot-png'; task_id = $task7.id; filename = 'homepage-preview.png'
                storage_key = $pngKey; mime_type = 'image/png'; size_bytes = $pngBytes.Length; created_at = $now - 3000
            },
            [pscustomobject]@{
                id = 'att-shot-txt'; task_id = $task7.id; filename = 'quarterly-notes.txt'
                storage_key = $txtKey; mime_type = 'text/plain'; size_bytes = $txtBytes.Length; created_at = $now - 2000
            },
            [pscustomobject]@{
                id = 'att-shot-pdf'; task_id = $task7.id; filename = 'old-wireframe.pdf'
                storage_key = $pdfKey; mime_type = 'application/pdf'; size_bytes = 2048; created_at = $now - 1000
            }
        )
        $doc | ConvertTo-Json -Depth 20 | Set-Content -Path $exportPath -Encoding UTF8
        $cliOut = & $command --store $script:store import $exportPath --replace --yes 2>&1 | Out-String
        if ($LASTEXITCODE -ne 0) { throw "import failed: $cliOut" }

        Start-Sleep -Seconds 2
        Invoke-Ui 'card-WEB-7'
        Wait 'panel-attachment-att-shot-png' 10000
        Wait 'panel-attachment-att-shot-txt' 10000
        Wait 'panel-attachment-att-shot-pdf' 10000
        Ui scroll-into-view 'panel-attachment-att-shot-pdf' | Out-Null
        Start-Sleep -Milliseconds 500
        Shot 'attachments-filled'
        Invoke-Ui 'panel-close'
    }

    Step 'export and import a file' {
        $file = $env:APP_PICK_FILE
        Invoke-Ui 'menu-file'
        Invoke-Ui 'command-export'
        Start-Sleep -Seconds 2
        if (-not (Test-Path $file)) { throw 'export wrote no file' }
        $json = Get-Content $file -Raw | ConvertFrom-Json
        if (-not $json.version) { throw 'export has no version' }
        Invoke-Ui 'menu-file'
        Invoke-Ui 'command-import'
        Wait 'import-question'
        Shot 'import-question' -Screen
        Invoke-Ui 'Merge' --type Button
        Wait 'import-complete'
        Shot 'import-complete' -Screen
        Invoke-Ui 'OK' --type Button
        Gone 'import-complete'
    }

    Step 'new project' {
        Keys 'ctrl+shift+n'
        Wait 'new-project-name'
        Set-UiValue 'new-project-name' 'Garden'
        Shot 'new-project'
        Invoke-Ui 'new-project-create'
        Wait 'spacebar-project-GAR'
        $projects = Agent projects
        if (-not (@($projects) | Where-Object { $_.key -eq 'GAR' })) { throw 'GAR is not in the store' }
        Shot 'new-project-created'
    }

    Step 'planning helpers preview, add, and undo' {
        '' | & $command --store $script:store provider add "http://127.0.0.1:$planPort/v1" pretend | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'The pretend provider was not added' }
        Invoke-Ui 'spacebar-project-WEB'
        Keys 'ctrl+7'
        Wait 'planning-send'
        Shot 'planning-ask' -Screen
        # The dialog starts at Break it down, which needs a task.
        Ui focus 'planning-task' | Out-Null
        Ui send-keys 'down' --via send-input | Out-Null
        $before = @(Agent tasks WEB --all).Count
        Invoke-Ui 'planning-send'
        Wait 'planning-title-1' 30000
        Wait 'planning-usage'
        Shot 'planning-preview' -Screen
        if (@(Agent tasks WEB --all).Count -ne $before) { throw 'A preview changed the board' }
        Set-UiValue 'planning-title-1' 'Edited before adding'
        Invoke-Ui 'planning-include-3'
        Invoke-Ui 'planning-add'
        Wait 'planning-undo'
        Shot 'planning-added' -Screen
        $after = @(Agent tasks WEB --all)
        if ($after.Count -ne $before + 2) { throw "Expected 2 new items, found $($after.Count - $before)" }
        if (-not ($after | Where-Object title -eq 'Edited before adding')) { throw 'The edited title was not used' }
        Invoke-Ui 'planning-undo'
        Gone 'planning-undo'
        if (@(Agent tasks WEB --all).Count -ne $before) { throw 'Undo left something behind' }
    }

    Step 'keyboard shortcuts cheat sheet' {
        Invoke-Ui 'menu-help'
        Invoke-Ui 'command-shortcuts'
        Wait 'shortcuts-dialog'
        Shot 'shortcuts-dialog' -Screen
        Keys 'esc'
        Gone 'shortcuts-dialog'
    }

    Step 'settings window' {
        Invoke-Ui 'menu-file'
        Invoke-Ui 'command-settings'
        $script:main = $script:appId
        $script:appId = 'Mugen Settings'
        try {
            Wait 'settings-window' 15000
            foreach ($tab in 'general', 'appearance', 'sidebar', 'board', 'data', 'github', 'agents', 'connectors', 'icon') {
                Invoke-Ui "settings-tab-$tab"
                Start-Sleep -Milliseconds 500
                Shot "settings-$tab"
                if ($tab -eq "agents") {
                    Wait "provider-test"
                    Shot "add-provider"
                }
            }
            Invoke-Ui 'settings-tab-general'
            Wait 'setting-morning-reminder'
            Ui scroll-into-view 'setting-opens-links' | Out-Null
            Shot 'settings-reminder'
            Set-UiValue 'settings-search' 'backup'
            Wait 'settings-result-automaticBackups'
            Shot 'settings-search'
            Invoke-Ui 'settings-result-automaticBackups'
            Wait 'setting-backups'
            Wait 'setting-backup-attachments'
            Invoke-Ui 'settings-tab-general'
        } finally {
            $script:appId = $script:main
        }
    }

    Step 'connectors: set up and run S3 Sync' {
        Invoke-Ui 'menu-file'
        Invoke-Ui 'command-connectors'
        $script:main = $script:appId
        $script:appId = 'Mugen Settings'
        try {
            Wait 'connector-add'
            Shot 'connectors-none'
            Invoke-Ui 'connector-add'
            Wait 'connector-add-dialog'
            Shot 'connector-add'
            Invoke-Ui 'PrimaryButton'
            Gone 'connector-add-dialog'
            Wait 'connector-field-s3-endpoint'
            Shot 'connector-added'

            # It can't be turned on before it has what it needs, and says so.
            Invoke-Ui 'connector-switch-s3'
            Start-Sleep -Milliseconds 500
            if ((Agent connector show s3).enabled) { throw 'S3 Sync turned on without its settings' }

            Set-Field 'connector-field-s3-endpoint' "http://127.0.0.1:$s3Port"
            Set-Field 'connector-field-s3-region' 'us-east-1'
            Set-Field 'connector-field-s3-bucket' 'boards'
            Set-Field 'connector-field-s3-prefix' "$theme/"
            $secrets = [ordered]@{ access_key = 'test-access'; secret_key = 'wrong'; passphrase = 'correct horse battery staple' }
            foreach ($key in $secrets.Keys) {
                Set-UiValue "connector-field-s3-$key" $secrets[$key]
                Invoke-Ui "connector-field-s3-$key-save"
                Wait "connector-field-s3-$key-replace"
            }

            # Validate says what's wrong, then that it works.
            Invoke-Ui 'connector-validate-s3'
            Wait 'connector-answer-s3' 30000
            if ((Ui get-property 'connector-answer-s3' --property Name) -notmatch 'Failed:') { throw 'A wrong secret key passed Validate' }
            Ui scroll-into-view 'connector-validate-s3' | Out-Null
            Shot 'connector-refused'
            Invoke-Ui 'connector-field-s3-secret_key-replace'
            Set-UiValue 'connector-field-s3-secret_key' 'test-secret/key+1'
            Invoke-Ui 'connector-field-s3-secret_key-save'
            Wait 'connector-field-s3-secret_key-replace'
            Invoke-Ui 'connector-validate-s3'
            $said = ''
            foreach ($try in 1..30) {
                Start-Sleep -Seconds 1
                try { $said = Ui get-property 'connector-answer-s3' --property Name } catch { $said = '' }
                if ($said -match 'Done:') { break }
            }
            if ($said -notmatch 'Done:') { throw "Validate did not succeed: $said" }
            Shot 'connector-validated'

            Invoke-Ui 'connector-switch-s3'
            Start-Sleep -Seconds 1
            if (-not (Agent connector show s3).enabled) { throw 'S3 Sync is not on' }
            # Turning it on runs it at once; the button says Stop until that ends.
            $run = $null
            foreach ($first in $true, $false) {
                $before = $run.started
                if (-not $first) {
                    Wait 'connector-run-s3' 30000
                    Invoke-Ui 'connector-run-s3'
                }
                foreach ($try in 1..30) {
                    Start-Sleep -Seconds 1
                    $run = (Agent connector show s3).last_run
                    if ($run -and $run.call -eq 'run' -and $run.started -ne $before) { break }
                }
                if ($run.started -eq $before) { throw 'S3 Sync did not run' }
            }
            if (-not $run -or $run.exit_code -ne 0 -or $run.error) { throw "S3 Sync did not run: $($run | ConvertTo-Json)" }
            Write-Host "S3 Sync: $($run.status)"
            Start-Sleep -Seconds 2
            Shot 'connector-ran'

            Invoke-Ui 'connector-more-s3'
            Invoke-Ui 'connector-log-s3'
            Wait 'connector-log-dialog'
            Shot 'connector-log'
            Invoke-Ui 'CloseButton'
            Gone 'connector-log-dialog'

            Set-UiValue 'settings-search' 'passphrase'
            Wait 'settings-result-connector.s3.passphrase'
            Invoke-Ui 'settings-result-connector.s3.passphrase'
            Wait 'connector-field-s3-passphrase-replace'

            Invoke-Ui 'connector-more-s3'
            Invoke-Ui 'connector-remove-s3'
            Wait 'confirmation'
            Shot 'connector-remove'
            Invoke-Ui 'PrimaryButton'
            Gone 'connector-field-s3-endpoint' 40000
            Wait 'connector-add'
        } finally {
            $script:appId = $script:main
        }
    }

    Step 'quick add from any app' {
        $script:main = $script:appId
        # This script takes the first shortcut, as another program would.
        if (-not [OpenBoardTests.Window]::RegisterHotKey([IntPtr]::Zero, 7, 6, 0x20)) { throw 'Ctrl+Shift+Space is taken already' }
        try {
            $script:appId = 'Mugen Settings'
            Invoke-Ui 'settings-tab-general'
            Wait 'setting-quick-add-shortcut'
            Ui scroll-into-view 'setting-quick-add-shortcut' | Out-Null
            Ui focus 'setting-quick-add-shortcut' | Out-Null
            Press 0x28
            Wait 'setting-quick-add-taken'
            Shot 'quick-add-shortcut-taken'
            Ui focus 'setting-quick-add-shortcut' | Out-Null
            Press 0x28
            Gone 'setting-quick-add-taken'
        } finally {
            [OpenBoardTests.Window]::UnregisterHotKey([IntPtr]::Zero, 7) | Out-Null
            $script:appId = $script:main
        }
        $window = [IntPtr][long]$script:window
        [OpenBoardTests.Window]::ShowWindowAsync($window, 6) | Out-Null
        Until 'Mugen to be minimized' { [OpenBoardTests.Window]::IsIconic($window) } | Out-Null
        try {
            Press 0x11, 0x12, 0x20
            Until 'the Quick Add window' { Test-Window 'Quick Add' } | Out-Null
            $script:appId = 'Quick Add'
            Wait 'quick-add-line'
            Set-UiValue 'quick-add-line' 'Noted elsewhere #WEB'
            Wait 'quick-add-chip-project'
            Shot 'quick-add-any-app'
            Ui focus 'quick-add-line' | Out-Null
            Press 0x0D
            Until 'the Quick Add window to close' { -not (Test-Window 'Quick Add') } | Out-Null
            if (@(Agent search 'Noted elsewhere').Count -ne 1) { throw 'the item is not in the store' }
            if (-not [OpenBoardTests.Window]::IsIconic($window)) { throw 'Mugen came forward' }
        } finally {
            $script:appId = $script:main
            [OpenBoardTests.Window]::ShowWindowAsync($window, 3) | Out-Null
        }
    }

    # The icon itself may be behind the taskbar's arrow, so this says to Mugen what Windows says after a right-click.
    function Open-TrayMenu {
        $tray = [OpenBoardTests.Window]::FindWindow('Static', 'Mugen tray')
        [OpenBoardTests.Window]::PostMessage($tray, 0x8001, [IntPtr]((600 -shl 16) -bor 700), [IntPtr]0x7B) | Out-Null
        Until 'the tray menu' { [OpenBoardTests.Window]::FindWindow('#32768', [NullString]::Value) -ne [IntPtr]::Zero } | Out-Null
        Start-Sleep -Milliseconds 300
    }
    # Straight to the menu: with Mugen's window away, another program may be in front.
    function Send-MenuKeys([byte[]] $keys) {
        $tray = [OpenBoardTests.Window]::FindWindow('Static', 'Mugen tray')
        foreach ($key in $keys) {
            [OpenBoardTests.Window]::PostMessage($tray, 0x100, [IntPtr][int]$key, [IntPtr]::Zero) | Out-Null
            Start-Sleep -Milliseconds 150
        }
    }
    function Close-Window([IntPtr] $window) {
        [OpenBoardTests.Window]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        Until 'the window to go to the tray' { -not [OpenBoardTests.Window]::IsWindowVisible($window) } | Out-Null
    }
    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

    Step 'tray icon and start at login' {
        $window = [IntPtr][long]$script:window
        $log = Join-Path $folder 'app.log'
        $script:main = $script:appId
        $before = (Get-ItemProperty $runKey -ErrorAction SilentlyContinue).Mugen
        $script:appId = 'Mugen Settings'
        try {
            Invoke-Ui 'settings-tab-general'
            Wait 'setting-tray-icon'
            Ui scroll-into-view 'setting-starts-at-login' | Out-Null
            Invoke-Ui 'setting-tray-icon'
            Invoke-Ui 'setting-starts-at-login'
            Shot 'settings-tray'
        } finally {
            $script:appId = $script:main
        }
        Until 'the tray icon' { Select-String -Path $log -Pattern 'tray icon shown' -Quiet } | Out-Null
        if ((Get-ItemProperty $runKey -ErrorAction SilentlyContinue).Mugen -ne $before) { throw 'a test run changed what starts with Windows' }

        Agent add WEB 'Cake & coffee' --due (Get-Date -Format 'yyyy-MM-dd') | Out-Null
        Start-Sleep -Seconds 2
        Open-TrayMenu
        Shot-Screen 'tray-menu'
        Send-MenuKeys 0x1B
        Until 'the menu to close' { [OpenBoardTests.Window]::FindWindow('#32768', [NullString]::Value) -eq [IntPtr]::Zero } | Out-Null

        # Closed, Mugen goes on, and an item from the menu brings it back.
        Close-Window $window
        if ($process.HasExited) { throw 'closing the window quit Mugen' }
        if (Test-Window 'Mugen Settings') { throw 'Settings stayed open' }
        Shot-Screen 'tray-still-open'
        Open-TrayMenu
        # From the bottom: Quit, Open Mugen, Quick Add, the last item.
        Send-MenuKeys 0x26, 0x26, 0x26, 0x26, 0x0D
        Until 'the window to come back' { [OpenBoardTests.Window]::IsWindowVisible($window) } | Out-Null
        Wait 'panel-id'
        $opened = [regex]::Match((Ui get-value 'panel-id'), '[A-Z]+-\d+').Value
        $due = (Agent show $opened).due
        if (-not $due -or $due -gt (Get-Date -Format 'yyyy-MM-dd')) { throw "$opened is due '$due', not today or late" }
        Shot 'tray-item-opened'

        # Explorer started again and asks for the icons.
        $shown = @(Select-String -Path $log -Pattern 'tray icon shown').Count
        $tray = [OpenBoardTests.Window]::FindWindow('Static', 'Mugen tray')
        [OpenBoardTests.Window]::PostMessage($tray, [OpenBoardTests.Window]::RegisterWindowMessage('TaskbarCreated'), [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        Until 'the icon to be back' { @(Select-String -Path $log -Pattern 'tray icon shown').Count -gt $shown } | Out-Null

        # Started again, the Mugen that is there shows its window.
        Close-Window $window
        $second = Start-Process -FilePath $exe -PassThru
        if (-not $second.WaitForExit(20000)) { Stop-Process -Id $second.Id -Force; throw 'a second Mugen stayed open' }
        Until 'the window to come back' { [OpenBoardTests.Window]::IsWindowVisible($window) } | Out-Null

        Close-Window $window
        Open-TrayMenu
        Send-MenuKeys 0x26, 0x0D
        if (-not $process.WaitForExit(20000)) { throw 'Quit left Mugen open' }
    }

    Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 1

    Step 'started by Windows, Mugen stays out of the way' {
        $log = Join-Path $folder 'app.log'
        foreach ($icon in 'true', 'false') {
            $env:APP_SET = "appearance=$theme,launchPage=home,trayIcon=$icon"
            Remove-Item $log
            $quiet = Start-Process -FilePath $exe -ArgumentList '--background' -PassThru
            try {
                Until 'Mugen to start' { Select-String -Path $log -Pattern 'window shown' -Quiet } 40 | Out-Null
                $window = [OpenBoardTests.Window]::FindWindow('WinUIDesktopWin32WindowClass', 'Mugen')
                if ($window -eq [IntPtr]::Zero) { throw 'no window' }
                if ($icon -eq 'false') { Until 'Mugen to be minimized' { [OpenBoardTests.Window]::IsIconic($window) } | Out-Null }
                # Windows starts it once more: that one goes, and the first stays out of the way.
                $again = Start-Process -FilePath $exe -ArgumentList '--background' -PassThru
                if (-not $again.WaitForExit(20000)) { Stop-Process -Id $again.Id -Force; throw 'a second Mugen stayed open in the background' }
                if ($icon -eq 'true') {
                    if ([OpenBoardTests.Window]::IsWindowVisible($window)) { throw 'the window is not in the tray' }
                    $second = Start-Process -FilePath $exe -PassThru
                    if (-not $second.WaitForExit(20000)) { Stop-Process -Id $second.Id -Force; throw 'a second Mugen stayed open' }
                } else {
                    if (-not [OpenBoardTests.Window]::IsIconic($window)) { throw 'the second start brought the window forward' }
                    [OpenBoardTests.Window]::ShowWindowAsync($window, 9) | Out-Null
                }
                $script:appId = "$($quiet.Id)"
                Wait 'home-greeting' 30000
                Shot "background-tray-$icon"
            } finally {
                Stop-Process -Id $quiet.Id -Force -ErrorAction SilentlyContinue
                Start-Sleep -Seconds 1
            }
        }
    }
}
Stop-Process -Id $s3Server.Id -Force -ErrorAction SilentlyContinue
Stop-Process -Id $planServer.Id -Force -ErrorAction SilentlyContinue

if ($script:failures.Count -gt 0) {
    Write-Host "`n$($script:failures.Count) step(s) failed:`n  $($script:failures -join "`n  ")"
    exit 1
}
Write-Host "`nAll UI steps passed."
