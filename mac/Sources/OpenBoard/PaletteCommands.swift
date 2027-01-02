import OpenBoardCore
import SwiftUI

/// An action ⌘K can run, like Arc's Command Bar: app commands, the current project's commands, and
/// commands for the selected work item. A query matches a command when every word starts a word of
/// its title (or its extra keywords).
struct PaletteCommand: Identifiable {
    let id: String
    let title: String
    let symbol: String
    var shortcut: String?
    var keywords = ""
    let run: (AppModel) -> Void

    func matches(_ words: [String]) -> Bool {
        let haystack = (title + " " + keywords).lowercased()
            .split(whereSeparator: { !$0.isLetter && !$0.isNumber })
        return words.allSatisfy { word in haystack.contains { $0.hasPrefix(word) } }
    }

    /// Every command that makes sense right now.
    static func available(in model: AppModel) -> [PaletteCommand] {
        var commands: [PaletteCommand] = [
            PaletteCommand(id: "new-task", title: "New Work Item…", symbol: "square.and.pencil", shortcut: "⌘N",
                           keywords: "create add task issue") { $0.beginNewTask() },
            PaletteCommand(id: "quick-add", title: "Quick Add…", symbol: "text.badge.plus", shortcut: "⌃⌘N",
                           keywords: "create new task line capture") { $0.beginQuickAdd() },
            PaletteCommand(id: "new-project", title: "New Project…", symbol: "plus.square", shortcut: "⇧⌘N",
                           keywords: "create add space") { $0.beginNewProject() },
            PaletteCommand(id: "add-github", title: "Add from GitHub…", symbol: "plus.square.on.square", shortcut: "⌥⇧⌘N",
                           keywords: "new project repository issues link") { $0.addFromGitHub() },
            PaletteCommand(id: "sharing-guide", title: "Sharing Guide", symbol: "list.number",
                           keywords: "team share invite join steps help") { $0.sharingSheet = .guide },
            PaletteCommand(id: "join", title: "Join a Shared Project…", symbol: "person.2", shortcut: "⌥⌘J",
                           keywords: "invitation link paste people") { $0.sharingSheet = .join(link: "") },
            PaletteCommand(id: "home", title: "Go to Home", symbol: "house", shortcut: "⌘0") { $0.destination = .home },
            PaletteCommand(id: "agents", title: "Go to Agents", symbol: "sparkles", shortcut: "⇧⌘J",
                           keywords: "runs claude codex waiting review") { $0.destination = .agents },
            PaletteCommand(id: "queue-go", title: model.agents.queue.isGoing ? "Pause the Agents’ Queue" : "Start the Agents’ Queue",
                           symbol: model.agents.queue.isGoing ? "pause" : "play", shortcut: "⌥⇧⌘J",
                           keywords: "agents go run line up") { $0.goOrPauseQueue() },
            PaletteCommand(id: "usage-limits", title: "Weekly Limits…", symbol: "gauge.with.dots.needle.33percent", shortcut: "⇧⌘L",
                           keywords: "agents usage tokens hours queue budget") { $0.isSettingUsageLimits = true },
            PaletteCommand(id: "all-projects", title: "All Projects…", symbol: "list.bullet", shortcut: "⌘P",
                           keywords: "list switch go projects") { $0.showProjectList() },
            PaletteCommand(id: "manage", title: "Manage Projects…", symbol: "folder.badge.gearshape", shortcut: "⌥⌘P",
                           keywords: "archive restore reorder") { $0.isManagingProjects = true },
            PaletteCommand(
                id: "sidebar", title: model.isSidebarVisible ? "Hide Sidebar" : "Show Sidebar",
                symbol: "sidebar.left", shortcut: "⌘S", keywords: "toggle"
            ) { $0.toggleSidebar() },
            PaletteCommand(
                id: "frame", title: model.showsPageFrame ? "Hide Page Frame" : "Show Page Frame",
                symbol: "rectangle.inset.filled", shortcut: "⌥⌘F", keywords: "toggle border window"
            ) { $0.showsPageFrame.toggle() },
            PaletteCommand(id: "connectors", title: "Show Connectors", symbol: "puzzlepiece.extension", shortcut: "⇧⌘K",
                           keywords: "sync integration settings") { $0.showConnectors() },
            PaletteCommand(id: "updates", title: "Check for Updates…", symbol: "arrow.down.circle", shortcut: "⇧⌘U",
                           keywords: "new version release download") { $0.showUpdates() },
        ]
        if model.hasInbox {
            commands.append(PaletteCommand(id: "inbox", title: "Go to Inbox", symbol: "tray", shortcut: "⌥⌘N",
                                           keywords: "mentions comments answers assigned notifications") { $0.showInbox() })
        }
        if model.inbox.inbox.unread > 0 {
            commands.append(PaletteCommand(id: "inbox-read", title: "Mark Inbox as Read", symbol: "checkmark.circle",
                                           shortcut: nil, keywords: "seen mentions comments") { $0.markInboxRead() })
        }
        if model.runsConnectors, !model.connectors.isEmpty {
            commands.append(PaletteCommand(id: "run-connectors", title: "Run All Connectors", symbol: "arrow.triangle.2.circlepath",
                                           shortcut: "⌥⌘R", keywords: "sync now") { $0.runAllConnectors() })
        }

        if model.canSaveView {
            commands.append(PaletteCommand(id: "save-view", title: "Save View…", symbol: "bookmark", shortcut: "⇧⌘V",
                                           keywords: "filter keep") { $0.beginSavingView() })
        }
        for view in (try? model.store.views(projectId: nil)) ?? [] {
            commands.append(PaletteCommand(id: "view-\(view.id)", title: view.name, symbol: "line.3.horizontal.decrease",
                                           keywords: "view filter") { $0.show(view) })
        }

        for (index, style) in HomeStyle.allCases.enumerated() {
            commands.append(PaletteCommand(id: "home-\(style)", title: "Home Page: \(style.title)", symbol: style.symbol,
                                           shortcut: "⌃⌘\(index + 1)", keywords: "today overview dashboard layout") {
                $0.defaults.set(style.rawValue, forKey: SettingKey.homeStyle)
                $0.destination = .home
            })
        }

        if let project = model.spaceProject {
            let name = project.name
            commands += [
                PaletteCommand(id: "theme", title: "Edit Theme of \(name)…", symbol: "paintpalette", shortcut: "⇧⌘T",
                               keywords: "color colour gradient grain") { $0.editTheme(of: project) },
                PaletteCommand(id: "icon", title: "Change Icon of \(name)…", symbol: "face.smiling", shortcut: "⌃⌘I",
                               keywords: "emoji symbol") { $0.changeIcon(of: project) },
                PaletteCommand(id: "rename-project", title: "Rename \(name)", symbol: "pencil", shortcut: "⌃⌘R",
                               keywords: "project") { $0.beginRename(project) },
                PaletteCommand(id: "settings", title: "Project Settings for \(name)…", symbol: "gearshape", shortcut: "⌥⌘,",
                               keywords: "key labels") { $0.projectBeingEdited = project },
                PaletteCommand(id: "github", title: "GitHub Repository of \(name)…", symbol: "arrow.triangle.pull", shortcut: "⇧⌘G",
                               keywords: "import issues link connect") { $0.showGitHub(for: project) },
                PaletteCommand(id: "planning", title: "Planning Helpers…", symbol: "sparkles", shortcut: "⌘7",
                               keywords: "ai break down draft tidy update ask suggest") { $0.showsPlanning = true },
                PaletteCommand(id: "module", title: "New Module in \(name)…", symbol: "shippingbox", shortcut: "⌃⌘M",
                               keywords: "create") { $0.newModule(in: project) },
                PaletteCommand(id: "archived-items", title: "Archived Work Items in \(name)…", symbol: "archivebox",
                               keywords: "restore") { $0.archiveProjectID = project.id },
                PaletteCommand(id: "archive", title: "Archive \(name)", symbol: "archivebox", shortcut: "⌃⌘A") {
                    $0.archiveProject(project)
                },
            ]
            if model.isShared(project) {
                commands.append(PaletteCommand(id: "people", title: "People in \(name)…", symbol: "person.2", shortcut: "⇧⌘S",
                                               keywords: "shared invite members") { $0.showPeople(of: project) })
                if model.canInvite(to: project) {
                    commands.append(PaletteCommand(id: "invite", title: "Invite Someone to \(name)…", symbol: "person.badge.plus",
                                                   shortcut: "⌥⌘I", keywords: "share link people") {
                        $0.sharingSheet = .invite(project, forMe: false)
                    })
                }
                if model.canSyncShared(project) {
                    commands.append(PaletteCommand(id: "sync-shared", title: "Sync \(name) Now", symbol: "arrow.triangle.2.circlepath",
                                                   shortcut: "⌥⌘S", keywords: "shared send get") { $0.syncShared(project) })
                }
                commands.append(PaletteCommand(id: "leave", title: "Leave \(name)…", symbol: "rectangle.portrait.and.arrow.right",
                                               keywords: "stop sharing") { $0.sharingSheet = .leave(project) })
            } else {
                commands.append(PaletteCommand(id: "share", title: "Share \(name)…", symbol: "person.2", shortcut: "⇧⌘S",
                                               keywords: "people invite project") { $0.showSharing(of: project) })
            }
            if model.canSyncGitHub(project) {
                commands.append(PaletteCommand(id: "github-sync", title: "Sync \(name) with GitHub Now", symbol: "arrow.triangle.2.circlepath",
                                               shortcut: "⌥⌘G", keywords: "issues refresh") { $0.syncGitHubAndTell(project) })
            }
            for (index, style) in OverviewStyle.allCases.enumerated() {
                commands.append(PaletteCommand(id: "overview-\(style)", title: "Overview: \(style.title)", symbol: style.symbol,
                                               shortcut: "⌥⌘\(index + 1)", keywords: "progress project layout") { model in
                    model.defaults.set(style.rawValue, forKey: SettingKey.overviewStyle)
                    model.destination = .project(project.id)
                    model.projectTab = .overview
                })
            }
            if !model.news.news.entries.isEmpty {
                commands.append(PaletteCommand(id: "news-read", title: "Mark Changes in \(name) as Read", symbol: "checkmark.circle",
                                               shortcut: "⌥⌘U", keywords: "news seen activity others") { $0.markNewsRead() })
            }
            for (index, tab) in ProjectTab.allCases.enumerated() where tab != .activity || model.hasActivity(project) {
                commands.append(PaletteCommand(id: "tab-\(tab)", title: "Go to \(tab.title)", symbol: tab.symbol,
                                               shortcut: "⌘\(index + 1)", keywords: name) { model in
                    model.destination = .project(project.id)
                    model.projectTab = tab
                })
            }
            for layout in WorkLayout.allCases {
                commands.append(PaletteCommand(id: "layout-\(layout)", title: "Show Work Items as \(layout.title)",
                                               symbol: layout.symbol, keywords: "board view layout") { model in
                    model.defaults.set(layout.rawValue, forKey: SettingKey.workLayout)
                    model.destination = .project(project.id)
                    model.projectTab = .workItems
                })
            }
            let foldable = model.foldableLanes
            for lane in foldable {
                let isFolded = model.isFolded(lane)
                commands.append(PaletteCommand(id: "fold-\(lane.id)", title: "\(isFolded ? "Unfold" : "Fold") \(lane.name)",
                                               symbol: isFolded ? "chevron.right" : "chevron.down",
                                               shortcut: lane.status == .backlog ? "⌥⌘B" : nil,
                                               keywords: "lane column board collapse hide show") {
                    $0.setFolded(!isFolded, lanes: [lane])
                })
            }
            if foldable.contains(where: model.isFolded) {
                commands.append(PaletteCommand(id: "unfold-all", title: "Unfold All Lanes", symbol: "chevron.right.2",
                                               shortcut: "⌥⇧⌘B", keywords: "lanes columns board expand show") {
                    $0.setFolded(false, lanes: foldable)
                })
            }
            for (index, group) in SwimlaneGroup.allCases.enumerated() {
                commands.append(PaletteCommand(id: "swimlanes-\(group)", title: "Swimlanes: \(group.title)",
                                               symbol: "rectangle.grid.1x2", shortcut: "⌃⌥\(index + 1)",
                                               keywords: "board group rows") { model in
                    model.defaults.set(group.rawValue, forKey: SettingKey.swimlanes)
                    model.defaults.set(WorkLayout.kanban.rawValue, forKey: SettingKey.workLayout)
                    model.destination = .project(project.id)
                    model.projectTab = .workItems
                })
            }
        }

        for project in model.projects {
            commands.append(PaletteCommand(id: "switch-\(project.id)", title: "Switch to \(project.name)",
                                           symbol: "arrow.left.arrow.right", keywords: project.key + " project space") {
                $0.pager.show(project.id, model: $0)
            })
        }

        if let task = model.selectedTask {
            let id = model.identifier(of: task)
            commands += [
                PaletteCommand(id: "task-rename", title: "Rename \(id)", symbol: "pencil", shortcut: "⇧⌘R",
                               keywords: "title task") { $0.beginRename(task) },
                PaletteCommand(id: "task-add-link", title: "Add Link to \(id)…", symbol: "link", shortcut: "⌘L",
                               keywords: "blocks relates evidence dependency") { $0.taskAddingLink = task },
                PaletteCommand(id: "task-add-subtask", title: "Add Subtask to \(id)…", symbol: "checklist", shortcut: "⌘J",
                               keywords: "child part split parent") { $0.beginSubtask(of: task) },
                PaletteCommand(id: "task-set-parent", title: "Set Parent of \(id)…", symbol: "arrow.turn.left.up", shortcut: "⌃⌘P",
                               keywords: "subtask part of child") { $0.chooseParent(of: task) },
                PaletteCommand(id: "task-attach-file", title: "Attach File to \(id)…", symbol: "paperclip", shortcut: "⇧⌘A",
                               keywords: "attachment upload add file") { $0.chooseAttachments(for: task) },
                PaletteCommand(id: "task-done", title: "Mark \(id) as Done", symbol: "checkmark.circle", shortcut: "⌘↩",
                               keywords: "complete finish close") { $0.setStatus(.done, of: task) },
                PaletteCommand(id: "task-pin", title: model.isPinned(.task, task.id, in: task.projectId)
                                   ? "Unpin \(id) from Sidebar" : "Pin \(id) to Sidebar",
                               symbol: "pin", keywords: "task") { model in
                    if model.isPinned(.task, task.id, in: task.projectId) {
                        model.unpin(.task, task.id)
                    } else {
                        model.pin(.task, task.id)
                    }
                },
                PaletteCommand(id: "task-archive", title: "Archive \(id)", symbol: "archivebox",
                               keywords: "hide remove task") { $0.archiveTask(task) },
                PaletteCommand(id: "task-delete", title: "Delete \(id)…", symbol: "trash", keywords: "remove task") {
                    $0.requestDelete(task)
                },
            ]
            if !model.isMine(task) {
                commands.append(PaletteCommand(id: "task-assign-me", title: "Assign \(id) to Me", symbol: "person",
                                               shortcut: "⇧⌘M", keywords: "assignee person take") { $0.assignToMe(task) })
            }
            for member in model.people(inProject: task.projectId) where !member.isMe && member.id != task.assigneeId {
                commands.append(PaletteCommand(id: "task-assign-\(member.id)", title: "Assign \(id) to \(member.name)", symbol: "person",
                                               keywords: "assignee person give") { $0.assign(task, to: member.id) })
            }
            if task.assigneeId != nil {
                commands.append(PaletteCommand(id: "task-unassign", title: "Unassign \(id)", symbol: "person.slash",
                                               keywords: "assignee person no one") { $0.assign(task, to: nil) })
            }
            if model.canStartWork(task) {
                commands.append(PaletteCommand(id: "task-start-work", title: "Start Work on \(id)…", symbol: "arrow.triangle.branch",
                                               shortcut: "⌃⌘B", keywords: "branch git worktree folder") { $0.taskStartingWork = task })
            }
            if let run = model.runToReview(task) {
                commands.append(PaletteCommand(id: "task-review-agent", title: "Review the Agent’s Work on \(id)…", symbol: "checkmark.circle",
                                               shortcut: "⇧⌘Y", keywords: "diff changes accept discard checks") {
                    $0.runBeingReviewed = run
                })
            }
            if model.canStartAgent(task) {
                commands.append(PaletteCommand(id: "task-start-agent", title: "Start with Agent on \(id)…", symbol: "sparkles",
                                               shortcut: "⇧⌘B", keywords: "ai claude codex opencode gemini terminal") {
                    $0.taskStartingAgent = task
                })
            }
            if model.canQueue(task) {
                commands.append(PaletteCommand(id: "task-queue-agent", title: "Add \(id) to the Agents’ Queue…", symbol: "list.number",
                                               shortcut: "⌃⌘J", keywords: "ai claude codex line up") {
                    $0.tasksBeingQueued = [task]
                })
            }
            if model.canCreateGitHubIssue(task) {
                commands.append(PaletteCommand(id: "task-github-issue", title: "Create GitHub Issue from \(id)…",
                                               symbol: "smallcircle.filled.circle", shortcut: "⌃⌘G", keywords: "send publish") {
                    $0.taskBecomingIssue = task
                })
            }
            if task.agentSession.holds {
                commands.append(PaletteCommand(id: "task-release", title: "Release \(id) from \(task.agent)",
                                               symbol: "sparkles", shortcut: "⌥⌘L", keywords: "agent claim unclaim") {
                    $0.releaseTask(task)
                })
            }
            for lane in model.lanes(forProject: task.projectId) where lane.id != task.laneId {
                commands.append(PaletteCommand(id: "task-lane-\(lane.id)", title: "Move \(id) to \(lane.name)",
                                               symbol: lane.status.symbol, keywords: "status lane") {
                    $0.moveTask(task.id, to: lane, at: 0)
                })
            }
            for priority in Priority.all where priority != task.priority {
                commands.append(PaletteCommand(id: "task-priority-\(priority)", title: "Set \(id) Priority to \(priority.title)",
                                               symbol: "chart.bar", keywords: "urgent important") {
                    $0.setPriority(priority, of: task)
                })
            }
        }
        return commands
    }
}
