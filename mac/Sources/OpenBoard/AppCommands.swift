import OpenBoardCore
import SwiftUI

private struct ModuleArchiveTarget: FocusedValueKey {
    typealias Value = Module
}

extension FocusedValues {
    var moduleArchiveTarget: Module? {
        get { self[ModuleArchiveTarget.self] }
        set { self[ModuleArchiveTarget.self] = newValue }
    }
}

struct AppCommands: Commands {
    let model: AppModel?
    @FocusedValue(\.moduleArchiveTarget) private var focusedModule
    // Settings, not the model: read here so the menu follows them.
    @AppStorage(SettingKey.workLayout, store: Launch.defaults) private var layout: WorkLayout = .kanban
    @AppStorage(SettingKey.showBacklogColumn, store: Launch.defaults) private var showsBacklog = true
    @AppStorage(SettingKey.showSubtasks, store: Launch.defaults) private var showsSubtasks = true
    @AppStorage(SettingKey.foldedLanes, store: Launch.defaults) private var folded = FoldedLanes()

    // SwiftUI re-reads these when AppKit updates the menus, which it does before matching a key
    // press, so they are current whenever a shortcut fires.

    private var selectedTask: TaskItem? {
        model?.selectedTask
    }

    private var hasProject: Bool {
        model?.selectedProject != nil
    }

    private var hasSpace: Bool {
        model?.spaceProject != nil
    }

    var body: some Commands {
        CommandGroup(after: .appInfo) {
            Button("Check for Updates…") { model?.showUpdates() }
                .keyboardShortcut("u", modifiers: [.command, .shift])
                .disabled(model == nil)
        }
        CommandGroup(replacing: .newItem) {
            Button("New Work Item…") { model?.beginNewTask() }
                .keyboardShortcut("n")
                .disabled(model == nil)
            Button("Quick Add…") { model?.beginQuickAdd() }
                .keyboardShortcut("n", modifiers: [.command, .control])
                .disabled(model == nil)
            Button("New Project…") { model?.beginNewProject() }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(model == nil)
            Button("Add from GitHub…") { model?.addFromGitHub() }
                .keyboardShortcut("n", modifiers: [.command, .option, .shift])
                .disabled(model == nil)
            Button("Join a Shared Project…") { model?.sharingSheet = .join(link: "") }
                .keyboardShortcut("j", modifiers: [.command, .option])
                .disabled(model == nil)
            Button("Sharing Guide") { model?.sharingSheet = .guide }
                .disabled(model == nil)
        }

        CommandMenu("Project") {
            Button("Change Icon…") { withSpace { $0.changeIcon(of: $1) } }
                .keyboardShortcut("i", modifiers: [.command, .control])
                .disabled(!hasSpace)
            Button("Rename") { withSpace { $0.beginRename($1) } }
                .keyboardShortcut("r", modifiers: [.command, .control])
                .disabled(!hasSpace)
            Button("Edit Theme…") { withSpace { $0.editTheme(of: $1) } }
                .keyboardShortcut("t", modifiers: [.command, .shift])
                .disabled(!hasSpace)
            Button("Project Settings…") { withSpace { $0.projectBeingEdited = $1 } }
                .keyboardShortcut(",", modifiers: [.command, .option])
                .disabled(!hasSpace)
            Divider()
            Button("New Module…") { withSpace { $0.newModule(in: $1) } }
                .keyboardShortcut("m", modifiers: [.command, .control])
                .disabled(!hasSpace)
            Button(focusedModule?.archived == true ? "Unarchive Module" : "Archive Module") {
                if let focusedModule { model?.setModuleArchived(focusedModule, archived: !focusedModule.archived) }
            }
            .keyboardShortcut("a", modifiers: [.command, .option, .shift])
            .disabled(focusedModule == nil)
            Divider()
            let isShared = model?.isShared(model?.spaceProject) == true
            Button(isShared ? "People…" : "Share Project…") { withSpace { $0.showSharing(of: $1) } }
                .keyboardShortcut("s", modifiers: [.command, .shift])
                .disabled(!hasSpace)
            Button("Invite Someone…") { withSpace { $0.sharingSheet = .invite($1, forMe: false) } }
                .keyboardShortcut("i", modifiers: [.command, .option])
                .disabled(model?.canInvite(to: model?.spaceProject) != true)
            Button("Sync Shared Project Now") { withSpace { $0.syncShared($1) } }
                .keyboardShortcut("s", modifiers: [.command, .option])
                .disabled(model?.canSyncShared(model?.spaceProject) != true)
            Button("Leave Project…") { withSpace { $0.sharingSheet = .leave($1) } }
                .disabled(!isShared)
            Divider()
            Button("GitHub…") { withSpace { $0.showGitHub(for: $1) } }
                .keyboardShortcut("g", modifiers: [.command, .shift])
                .disabled(!hasSpace)
            Button("Sync with GitHub Now") { withSpace { $0.syncGitHubAndTell($1) } }
                .keyboardShortcut("g", modifiers: [.command, .option])
                .disabled(model?.canSyncGitHub(model?.spaceProject) != true)
            Divider()
            Button("Export Project…") { withSpace { DataTransfer.exportProject($1, from: $0) } }
                .keyboardShortcut("e", modifiers: [.command, .option])
                .disabled(!hasSpace)
            Button("Archived Work Items…") { withSpace { $0.archiveProjectID = $1.id } }
                .disabled(!hasSpace)
            Button("Manage Projects…") { model?.isManagingProjects = true }
                .keyboardShortcut("p", modifiers: [.command, .option])
                .disabled(model == nil)
            Divider()
            Button("Archive Project") { withSpace { $0.archiveProject($1) } }
                .keyboardShortcut("a", modifiers: [.command, .control])
                .disabled(!hasSpace)
            Button("Delete Project…") { withSpace { $0.projectPendingDeletion = $1 } }
                .disabled(!hasSpace || model?.isShared(model?.spaceProject) == true)
        }

        CommandGroup(replacing: .importExport) {
            Button("Import…") {
                if let model { DataTransfer.importFile(into: model) }
            }
            .keyboardShortcut("i", modifiers: [.command, .shift])
            .disabled(model == nil)
            Button("Export…") {
                if let model { DataTransfer.exportFile(from: model) }
            }
            .keyboardShortcut("e", modifiers: [.command, .shift])
            .disabled(model == nil)
            Divider()
            Button("Run All Connectors") { model?.runAllConnectors() }
                .keyboardShortcut("r", modifiers: [.command, .option])
                .disabled(model?.runsConnectors != true || model?.connectors.isEmpty != false)
            Button("Show Connectors") { model?.showConnectors() }
                .keyboardShortcut("k", modifiers: [.command, .shift])
                .disabled(model == nil)
        }

        CommandGroup(replacing: .sidebar) {
            Button("Search…") { model?.isSearching = true }
                .keyboardShortcut("k")
                .disabled(model == nil)
            Divider()
            Button("Home") { model?.destination = .home }
                .keyboardShortcut("0")
                .disabled(model == nil)
            Button("Inbox") { model?.showInbox() }
                .keyboardShortcut("n", modifiers: [.command, .option])
                .disabled(model?.hasInbox != true)
            Button("Agents") { model?.destination = .agents }
                .keyboardShortcut("j", modifiers: [.command, .shift])
                .disabled(model == nil)
            ForEach(Array(ProjectTab.allCases.enumerated()), id: \.element) { index, tab in
                Button(tab.title) { model?.projectTab = tab }
                    .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")))
                    .disabled(!hasProject || (tab == .activity && model?.hasActivity(model?.selectedProject) != true))
            }
            Button("Mark Changes as Read") { model?.markNewsRead() }
                .keyboardShortcut("u", modifiers: [.command, .option])
                .disabled(model?.news.news.entries.isEmpty ?? true)
            Button("Filter by Words…") { model?.isFilteringByWords = true }
                .keyboardShortcut("f", modifiers: [.command, .shift])
                .disabled(!hasProject || model?.projectTab != .workItems)
            Button("Save View…") { model?.beginSavingView() }
                .keyboardShortcut("v", modifiers: [.command, .shift])
                .disabled(model?.canSaveView != true)
            Divider()
            Button("Next Project") {
                if let model { model.pager.showAdjacent(1, model: model) }
            }
            .keyboardShortcut(.rightArrow, modifiers: [.command, .option])
            .disabled(!hasSpace)
            Button("Previous Project") {
                if let model { model.pager.showAdjacent(-1, model: model) }
            }
            .keyboardShortcut(.leftArrow, modifiers: [.command, .option])
            .disabled(!hasSpace)
            Button("All Projects…") { model?.showProjectList() }
                .keyboardShortcut("p")
                .disabled(model?.projects.isEmpty ?? true)
            Menu("Go to Project") {
                ForEach(Array((model?.projects ?? []).prefix(9).enumerated()), id: \.element.id) { index, project in
                    Button(project.name) {
                        if let model { model.pager.show(project.id, model: model) }
                    }
                    .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: .control)
                }
            }
            .disabled(model?.projects.isEmpty ?? true)
            Divider()
            Button(model?.defaults.bool(forKey: SettingKey.showCommitDate) == false ? "Show Commit Date" : "Hide Commit Date") {
                guard let model else { return }
                model.defaults.set(!model.defaults.bool(forKey: SettingKey.showCommitDate), forKey: SettingKey.showCommitDate)
            }
            .keyboardShortcut("d", modifiers: [.command, .option])
            .disabled(model == nil)
            Button(model?.showsPageFrame == false ? "Show Page Frame" : "Hide Page Frame") { model?.showsPageFrame.toggle() }
                .keyboardShortcut("f", modifiers: [.command, .option])
                .disabled(model == nil)
            Button(model?.isSidebarVisible == false ? "Show Sidebar" : "Hide Sidebar") { model?.toggleSidebar() }
                .keyboardShortcut("s", modifiers: .command)
                .disabled(model == nil)
            // Only for lanes the board shows: in List view or without the Backlog column nothing would fold.
            let foldable = model?.foldableLanes(layout: layout, showsBacklog: showsBacklog) ?? []
            let backlog = foldable.first { $0.status == .backlog }
            let backlogIsFolded = backlog.map(folded.contains) ?? false
            Button(backlogIsFolded ? "Unfold Backlog" : "Fold Backlog") {
                if let model, let backlog { model.setFolded(!backlogIsFolded, lanes: [backlog]) }
            }
            .keyboardShortcut("b", modifiers: [.command, .option])
            .disabled(backlog == nil)
            Button("Unfold All Lanes") {
                model?.setFolded(false, lanes: foldable)
            }
            .keyboardShortcut("b", modifiers: [.command, .option, .shift])
            .disabled(!foldable.contains(where: folded.contains))
            Button(showsSubtasks ? "Hide Subtasks on the Board" : "Show Subtasks on the Board") { showsSubtasks.toggle() }
                .keyboardShortcut("h", modifiers: [.command, .control])
                .disabled(model == nil)
            Menu("Project Overview") {
                ForEach(Array(OverviewStyle.allCases.enumerated()), id: \.element) { index, style in
                    Button {
                        model?.defaults.set(style.rawValue, forKey: SettingKey.overviewStyle)
                        model?.projectTab = .overview
                    } label: {
                        if model?.defaults.choice(SettingKey.overviewStyle, default: OverviewStyle.standard) == style {
                            Label(style.title, systemImage: "checkmark")
                        } else {
                            Text(style.title)
                        }
                    }
                    .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: [.option, .command])
                }
            }
            .disabled(!hasProject)
            Menu("Home Page") {
                ForEach(Array(HomeStyle.allCases.enumerated()), id: \.element) { index, style in
                    Button {
                        model?.defaults.set(style.rawValue, forKey: SettingKey.homeStyle)
                        model?.destination = .home
                    } label: {
                        if model?.defaults.choice(SettingKey.homeStyle, default: HomeStyle.standard) == style {
                            Label(style.title, systemImage: "checkmark")
                        } else {
                            Text(style.title)
                        }
                    }
                    .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: [.control, .command])
                }
            }
            .disabled(model == nil)
            Menu("Swimlanes") {
                ForEach(Array(SwimlaneGroup.allCases.enumerated()), id: \.element) { index, group in
                    let selected = model?.defaults.choice(SettingKey.swimlanes, default: SwimlaneGroup.none) == group
                    Button {
                        model?.defaults.set(group.rawValue, forKey: SettingKey.swimlanes)
                    } label: {
                        if selected {
                            Label(group.title, systemImage: "checkmark")
                        } else {
                            Text(group.title)
                        }
                    }
                    .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: [.control, .option])
                }
            }
            .disabled(model == nil)
            Divider()
        }

        CommandMenu("Task") {
            Button("Planning Helpers…") { model?.showsPlanning = true }
                .keyboardShortcut("7")
                .disabled(!hasProject || model?.taskDraft != nil)
            Button("Open Commit") {
                if let task = selectedTask, let id = task.commitId { model?.openCommit(projectID: task.projectId, id: id) }
            }
            .keyboardShortcut("o", modifiers: [.command, .option])
            .disabled(selectedTask?.commitId == nil || model?.taskDraft != nil)
            Button("Copy Full Commit ID") {
                if let id = selectedTask?.commitId { CommitIDPresentation.copy(id) }
            }
            .keyboardShortcut("c", modifiers: [.command, .option])
            .disabled(selectedTask?.commitId == nil || model?.taskDraft != nil)
            Button("Open…") { if let model, let selectedTask { model.openInSheet(selectedTask) } }
                .keyboardShortcut("o")
                .disabled(selectedTask == nil)
            Button("Rename") { if let model, let selectedTask { model.beginRename(selectedTask) } }
                .keyboardShortcut("r", modifiers: [.command, .shift])
                .disabled(selectedTask == nil)
            Button("Add Link…") { if let model, let selectedTask { model.taskAddingLink = selectedTask } }
                .keyboardShortcut("l")
                .disabled(selectedTask == nil)
            Button("Add Subtask…") { if let model, let selectedTask { model.beginSubtask(of: selectedTask) } }
                .keyboardShortcut("j")
                .disabled(selectedTask == nil)
            Button(selectedTask.map { model?.unfoldedTaskIDs.contains($0.id) == true } == true ? "Fold Subtasks on Card" : "Show Subtasks on Card") {
                if let model, let selectedTask { model.toggleUnfolded(selectedTask) }
            }
            .keyboardShortcut("u", modifiers: [.command, .control])
            .disabled(selectedTask.flatMap { model?.subtaskCounts[$0.id] } == nil)
            Button(selectedTask?.parentId == nil ? "Set Parent…" : "Change Parent…") {
                if let model, let selectedTask { model.chooseParent(of: selectedTask) }
            }
            .keyboardShortcut("p", modifiers: [.command, .control])
            .disabled(selectedTask == nil)
            Button("Attach File…") { if let model, let selectedTask { model.chooseAttachments(for: selectedTask) } }
                .keyboardShortcut("a", modifiers: [.command, .shift])
                .disabled(selectedTask == nil)
            Button("Assign to Me") { if let model, let selectedTask { model.assignToMe(selectedTask) } }
                .keyboardShortcut("m", modifiers: [.command, .shift])
                .disabled(selectedTask == nil || selectedTask.map { model?.isMine($0) == true } == true)
            if let model, let selectedTask { AssignMenu(model: model, task: selectedTask) }
            Menu("Remind Me") {
                if let model, let selectedTask, model.canBeReminded(of: selectedTask) { ReminderChoices(model: model, task: selectedTask) }
            }
            .disabled(model?.canBeReminded(of: selectedTask) != true)
            Button("View Both Changes…") {
                if let model, let selectedTask, let clash = model.clashes(of: selectedTask).first {
                    model.sharingSheet = .both(selectedTask, clash)
                }
            }
            .keyboardShortcut("v", modifiers: [.command, .option])
            .disabled(model?.clashes(of: selectedTask).isEmpty != false)
            Divider()
            Button("Move to Next Lane") { moveSelectedTask(by: 1) }
                .keyboardShortcut("]")
                .disabled(!canMoveSelectedTask(by: 1))
            Button("Move to Previous Lane") { moveSelectedTask(by: -1) }
                .keyboardShortcut("[")
                .disabled(!canMoveSelectedTask(by: -1))
            Button("Mark as Done") {
                if let model, let selectedTask { model.setStatus(.done, of: selectedTask) }
            }
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(selectedTask == nil || selectedTask?.status == .done)
            Divider()
            Button("Start Work…") { if let model, let selectedTask { model.taskStartingWork = selectedTask } }
                .keyboardShortcut("b", modifiers: [.command, .control])
                .disabled(model?.canStartWork(selectedTask) != true)
            Button("Start with Agent…") { if let model, let selectedTask { model.taskStartingAgent = selectedTask } }
                .keyboardShortcut("b", modifiers: [.command, .shift])
                .disabled(model?.canStartAgent(selectedTask) != true)
            Button("Add to Agents’ Queue…") { if let model, let selectedTask { model.tasksBeingQueued = [selectedTask] } }
                .keyboardShortcut("j", modifiers: [.command, .control])
                .disabled(model?.canQueue(selectedTask) != true)
            QueueCommands(model: model)
            Button("Review Agent’s Work…") { if let model { model.runBeingReviewed = model.runToReview(selectedTask) } }
                .keyboardShortcut("y", modifiers: [.command, .shift])
                .disabled(model?.runToReview(selectedTask) == nil)
            InsertCommands()
            Button("Create GitHub Issue…") { if let model, let selectedTask { model.taskBecomingIssue = selectedTask } }
                .keyboardShortcut("g", modifiers: [.command, .control])
                .disabled(model?.canCreateGitHubIssue(selectedTask) != true)
            Divider()
            Button("Release from Agent") {
                if let model, let selectedTask { model.releaseTask(selectedTask) }
            }
            .keyboardShortcut("l", modifiers: [.command, .option])
            .disabled(selectedTask?.agentSession.holds != true)
            Button("Archive Task") {
                if let model, let selectedTask { model.archiveTask(selectedTask) }
            }
            .disabled(selectedTask == nil)
            Button("Delete Task…") {
                if let model, let selectedTask { model.requestDelete(selectedTask) }
            }
            .disabled(selectedTask == nil)
        }
    }

    /// Runs `action` on the project the sidebar shows.
    private func withSpace(_ action: (AppModel, Project) -> Void) {
        if let model, let project = model.spaceProject { action(model, project) }
    }

    private func canMoveSelectedTask(by offset: Int) -> Bool {
        guard let model, let selectedTask else { return false }
        return model.canMove(selectedTask, byLanes: offset)
    }

    private func moveSelectedTask(by offset: Int) {
        if let model, let selectedTask { model.move(selectedTask, byLanes: offset) }
    }
}

/// Start or Pause, Stop All, and the weekly limits, in the Task menu.
private struct QueueCommands: View {
    let model: AppModel?

    var body: some View {
        let queue = model?.agents.queue
        Button(queue?.isGoing == true ? "Pause Agents’ Queue" : "Start Agents’ Queue") { model?.goOrPauseQueue() }
            .keyboardShortcut("j", modifiers: [.command, .option, .shift])
            .disabled(queue?.items.isEmpty != false)
        // No shortcut: it ends work under way.
        Button("Stop All Agents of the Queue") { model?.stopQueue() }
            .disabled((queue?.atWork ?? 0) == 0 || model?.agents.isStoppingQueue == true)
        Button("Weekly Limits…") { model?.isSettingUsageLimits = true }
            .keyboardShortcut("l", modifiers: [.command, .shift])
            .disabled(model == nil)
    }
}
