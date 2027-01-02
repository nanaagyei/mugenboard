import AppKit
import OpenBoardCore
import SwiftUI

enum Destination: Hashable {
    case home
    /// Every agent started on this Mac, whatever the project.
    case agents
    /// What others did that is for the person here, in every project.
    case inbox
    /// A saved view of all projects, by id.
    case view(String)
    case project(String)
}

enum ProjectTab: String, CaseIterable, Identifiable {
    /// Activity shows only for a project with others in it (`hasActivity`).
    case overview, workItems, modules, labels, activity, dependencies

    var id: Self { self }

    var title: String {
        switch self {
        case .overview: "Overview"
        case .workItems: "Board"
        case .modules: "Modules"
        case .labels: "Labels"
        case .activity: "Activity"
        case .dependencies: "Dependencies"
        }
    }
}

struct DraggedTask: Equatable {
    let taskID: String
    let height: CGFloat
    var sourceTargetKey: String? = nil
    var sourceSwimlaneKey: String? = nil
    var target: DropTarget?
    /// Released: the lifted card is gliding home and the real card waits, unseen, in its final spot.
    var isLanding = false
}

/// The lane (and optional swimlane row) under a dragged card, and where the card would land.
struct DropTarget: Equatable {
    let laneID: String
    let slot: Int
    var swimlaneKey: String? = nil

    var targetKey: String {
        swimlaneKey.map { "\(laneID)::\($0)" } ?? laneID
    }
}

/// What the work item sheet edits: a new work item before it exists, or an existing one opened from
/// the task panel (`editingTaskID`).
struct TaskDraft: Identifiable {
    let id = UUID()
    var projectID: String
    var laneID: String
    var title = ""
    var notes = ""
    var kind: TaskKind = .task
    var priority: Priority = .noPriority
    var labelIDs: Set<String> = []
    var dueDate: String?
    var repeatRule: String?
    var commitID: String?
    var commitDate: String?
    var moduleID: String?
    var assigneeID: String?
    /// The work item being edited; `nil` for a new one.
    var editingTaskID: String?
    /// The work item as it was when the sheet opened, so saving changes only what the sheet changed.
    var base: TaskItem?
}

extension TaskDraft {
    init(editing task: TaskItem) {
        self.init(
            projectID: task.projectId, laneID: task.laneId, title: task.title, notes: task.notes, kind: task.kind,
            priority: task.priority, labelIDs: Set(task.labelIds), dueDate: task.dueDate, repeatRule: task.repeatRule, commitID: task.commitId, commitDate: task.commitDate,
            moduleID: task.moduleId, assigneeID: task.assigneeId, editingTaskID: task.id, base: task
        )
    }
}

/// What a new work item starts with where filters are on, so it doesn't drop out of view: what a new item
/// has anyway when that passes, else the first that does, in the menus' order.
extension TaskKind {
    static func passing(_ filter: Set<TaskKind>) -> TaskKind {
        filter.isEmpty || filter.contains(.task) ? .task : all.first(where: filter.contains) ?? .task
    }
}

extension Priority {
    static func passing(_ filter: Set<Priority>) -> Priority {
        filter.isEmpty || filter.contains(.noPriority) ? .noPriority : all.first(where: filter.contains) ?? .noPriority
    }
}

@Observable
final class AppModel {
    let store: ProjectStore
    let storePath: String
    let defaults: UserDefaults
    /// Installed connectors: their settings, and the scheduler that runs them while the app is open.
    let connectorHub: ConnectorHub
    /// Who is signed in to GitHub, the linked projects, and what each task has there.
    let gitHub: GitHubModel
    /// The AI tools on this Mac, and which one each project uses.
    let agents: AgentModel
    /// Loads the images in notes that are on the web.
    @ObservationIgnored let webImages: WebImages
    /// Shared projects, and those this Mac asked to join (`AppModel+Sharing.swift`).
    let sharing: SharingModel
    let news = NewsModel()
    let inbox = InboxModel()
    /// Shows system notifications. Tests and pictures have none.
    @ObservationIgnored var notices: Notices?
    /// Questions put off with Decide Later, by connector and text.
    @ObservationIgnored var putOffQuestions: Set<String> = []
    private(set) var connectors: [ConnectorInfo] = []
    /// False when `openboard connector serve` runs the connectors, so the app only shows them.
    private(set) var runsConnectors = false
    @ObservationIgnored private var seenConnectorGeneration: UInt64 = 0
    @ObservationIgnored private var signalSources: [any DispatchSourceSignal] = []

    private(set) var projects: [Project] = []
    /// Lanes of the selected project, backlog first.
    private(set) var lanes: [Lane] = []
    private(set) var labels: [TaskLabel] = []
    private(set) var modules: [Module] = []
    /// Everyone who is or was in any project, since Home shows work items of all of them.
    private(set) var people: [Member] = []
    /// The person at this Mac; their name is empty until they set it.
    private(set) var profile = Profile(name: "", color: "blue", icon: "")
    /// Tasks of the selected project, or of every active project on Home.
    private(set) var tasks: [TaskItem] = []
    private var tasksByLane: [String: [TaskItem]] = [:] {
        didSet {
            let counts = SubtaskCount.byParent(tasks)
            if counts != subtaskCounts { subtaskCounts = counts }
            let parents = counts.isEmpty ? [:] : Dictionary(uniqueKeysWithValues: tasks.filter { counts[$0.id] != nil }.map { ($0.id, $0) })
            if parents != loadedParents { loadedParents = parents }
        }
    }
    /// Subtasks of the loaded tasks, by parent. Every card asks, so they're counted once per change.
    private(set) var subtaskCounts: [String: SubtaskCount] = [:]
    private(set) var loadedParents: [String: TaskItem] = [:]
    /// Items whose card lists their subtasks, until the app quits.
    var unfoldedTaskIDs: Set<String> = []
    @ObservationIgnored private(set) var taskRevision: UInt64 = 0
    /// Bumped by every reload. Lookups for a project that isn't open read the store directly, which
    /// SwiftUI can't watch, so they read this too and their views redraw when the data changes.
    private(set) var storeRevision: UInt64 = 0
    /// Sidebar pins of every active project.
    private(set) var pinsByProject: [String: [Pin]] = [:]
    /// Open task IDs blocked by an unfinished, unarchived blocker.
    private(set) var blockedTaskIDs: Set<String> = [] {
        didSet {
            let freed = oldValue.subtracting(blockedTaskIDs)
            guard !freed.isEmpty, let ready = attempt({ try store.newlyReady(blockedBefore: Array(freed)) }), !ready.isEmpty else { return }
            readyTasks = ready
        }
    }
    /// Items that can start because what they waited for was just finished, said in a bar for a moment.
    var readyTasks: [TaskItem] = []
    /// Items with an open subtask, and one whose last subtask was just done, offered in a bar for a moment.
    @ObservationIgnored private var waitingParents: [String] = []
    var partsDone: TaskItem?

    var homeFilter = HomeFilter()

    var destination: Destination? = .home {
        didSet {
            guard destination != oldValue else { return }
            boardDrag.leaveProject(model: self)
            selectedTaskID = nil
            addingTaskInLaneID = nil
            newTaskTitles = [:]
            lanesFoldedWhileTyping = []
            clearFilters()
            news.startOver()
            if projectTab == .activity { projectTab = .workItems }
            if case .project(let id) = destination {
                defaults.set(id, forKey: SettingKey.lastProjectID)
                lastSpaceID = id
            }
            reloadTasks()
        }
    }
    var projectTab: ProjectTab = .workItems {
        didSet {
            guard projectTab != oldValue else { return }
            selectedTaskID = nil
            addingTaskInLaneID = nil
            reloadActivity()
        }
    }
    var selectedTaskID: String? {
        didSet {
            if renamingTaskID != nil && renamingTaskID != selectedTaskID { renamingTaskID = nil }
            if panelTitleTaskID != nil && panelTitleTaskID != selectedTaskID { panelTitleTaskID = nil }
            if selectedTaskID != oldValue { lookAtSelected() }
        }
    }
    /// The task whose title is being edited in place on its card or row.
    var renamingTaskID: String?
    /// The task whose title the side panel should select for typing, on pages whose rows have no field
    /// of their own (Home and Overview).
    var panelTitleTaskID: String?
    var addingTaskInLaneID: String?
    /// Titles being typed for new tasks, by lane, kept while a lane is folded.
    var newTaskTitles: [String: String] = [:]
    /// Lanes folded while their new-task field was open: unfolded, they open it again.
    var lanesFoldedWhileTyping: Set<String> = []
    var dragging: DraggedTask?
    /// The task that was just dropped; its card skips the move animation for a moment.
    var settlingTaskID: String?
    @ObservationIgnored let boardDrag = BoardDrag()
    @ObservationIgnored lazy var boardMoveWriter = BoardMoveWriter(store: store)
    @ObservationIgnored let pager = SpacePager()
    /// The project the sidebar showed last, kept while Home is open.
    private var lastSpaceID: String?

    /// What the board is narrowed to. The core decides what passes (`passingTaskIDs`).
    var filter: TaskFilter = .none {
        didSet { if filter != oldValue { reloadPassing() } }
    }
    /// The project's items that pass the filter, or nil while none is set.
    private(set) var passingTaskIDs: Set<String>?
    /// The open project's saved views, then those of all projects.
    private(set) var views: [SavedView] = []

    var priorityFilter: Set<Priority> {
        get { Set(filter.priorities) }
        set { filter.priorities = Array(newValue) }
    }
    var labelFilter: Set<String> {
        get { Set(filter.labelIds) }
        set { filter.labelIds = newValue.sorted() }
    }
    var kindFilter: Set<TaskKind> {
        get { Set(filter.kinds) }
        set { filter.kinds = Array(newValue) }
    }
    var modulesFilter: Set<String> {
        get { Set(filter.moduleIds) }
        set { filter.moduleIds = newValue.sorted() }
    }
    /// The module, while the board shows just one.
    var moduleFilter: String? {
        get { filter.moduleIds.count == 1 ? filter.moduleIds.first : nil }
        set { filter.moduleIds = newValue.map { [$0] } ?? [] }
    }
    /// Member ids; an empty one stands for unassigned work items.
    var personFilter: Set<String> {
        get { Set(filter.people) }
        set { filter.people = newValue.sorted() }
    }
    var statusFilter: Set<TaskStatus> {
        get { Set(filter.statuses) }
        set { filter.statuses = Array(newValue) }
    }
    var dueFilter: Set<DueWindow> {
        get { Set(filter.due) }
        set { filter.due = Array(newValue) }
    }
    /// Only items that wait for another one.
    var showsOnlyBlocked: Bool {
        get { filter.blocked }
        set { filter.blocked = newValue }
    }

    var isSidebarVisible = true
    /// The hidden sidebar is slid in over the page while the pointer is on it (`ContentView`).
    @ObservationIgnored var isSidebarPeeking = false
    /// How far each project's sidebar page is scrolled (`SpacePage`).
    @ObservationIgnored var sidebarScrollOffsets: [String: CGFloat] = [:]
    var isFullScreen = false
    /// In full screen, the center line of the traffic lights while the menu bar shows them.
    var fullScreenLightsY: CGFloat?

    // Things that open over the window: the search bar, sheets, popovers, and prompts. Only one is
    // open at a time: opening one closes the rest (see `opened`), so ⌘K over the New work item sheet,
    // or ⌘N over search, swaps one for the other.

    var isSearching = false {
        didSet {
            if isSearching { opened(.search) } else { searchQuery = "" }
        }
    }
    var searchQuery = ""
    /// The setting ⌘K opened the Settings window at (a `SettingEntry` id). The window shows its pane,
    /// highlights the row, and clears this after a moment.
    var revealedSetting: String?
    var taskDraft: TaskDraft? {
        didSet { if taskDraft != nil { opened(.newTask) } }
    }
    var showsPlanning = false {
        didSet { if showsPlanning { opened(.planning) } }
    }
    var taskAddingLink: TaskItem? {
        didSet { if taskAddingLink != nil { opened(.addLink) } else { isChoosingParent = false } }
    }
    /// The link sheet opens at "Part of".
    var isChoosingParent = false
    /// The task panel should put the caret in its subtask field.
    var isAskedForSubtask = false
    /// The project being set up on the sidebar's New Project page. Saved only by Create.
    var projectDraft: Project?
    /// Whether the key on the New Project page was typed rather than suggested from the name.
    var draftKeyEdited = false
    /// The project whose theme editor is open beside the sidebar.
    var themeEditorProjectID: String? {
        didSet { if themeEditorProjectID != nil { opened(.themeEditor) } }
    }
    /// The project whose name is being edited in place in the sidebar.
    var renamingProjectID: String?
    /// The project whose icon popover is open beside the sidebar.
    var iconEditorProjectID: String? {
        didSet { if iconEditorProjectID != nil { opened(.iconEditor) } }
    }
    var isManagingProjects = false {
        didSet { if isManagingProjects { opened(.manageProjects) } }
    }
    /// The list of all projects, a popover over the sidebar's bottom bar.
    var isShowingProjectList = false {
        didSet { if isShowingProjectList { opened(.projectList) } }
    }
    /// The project whose archived work items are listed in a sheet.
    var archiveProjectID: String? {
        didSet { if archiveProjectID != nil { opened(.archive) } }
    }
    var commitBeingViewed: ViewedCommit? {
        didSet { if commitBeingViewed != nil { opened(.commit) } }
    }
    var projectBeingEdited: Project? {
        didSet { if projectBeingEdited != nil { opened(.projectSettings) } }
    }
    var projectPendingDeletion: Project? {
        didSet { if projectPendingDeletion != nil { opened(.projectDeletion) } }
    }
    var labelPendingDeletion: TaskLabel? {
        didSet { if labelPendingDeletion != nil { opened(.labelDeletion) } }
    }
    var laneBeingRenamed: Lane? {
        didSet { if laneBeingRenamed != nil { opened(.laneRename) } }
    }
    var lanePendingDeletion: Lane? {
        didSet { if lanePendingDeletion != nil { opened(.laneDeletion) } }
    }
    var commentPendingDeletion: Comment? {
        didSet { if commentPendingDeletion != nil { opened(.commentDeletion) } }
    }
    var subtasksAsking: SubtasksQuestion? {
        didSet { if subtasksAsking != nil { opened(.openSubtasks) } }
    }
    var taskPendingDeletion: TaskItem? {
        didSet { if taskPendingDeletion != nil { opened(.taskDeletion) } }
    }
    /// A connector whose last run asked a question, shown over the window until it's answered or
    /// put off (`AppModel+Connectors.swift`).
    var connectorAsking: ConnectorInfo? {
        didSet { if connectorAsking != nil { opened(.connectorQuestion) } }
    }
    var moduleBeingEdited: Module? {
        didSet { if moduleBeingEdited != nil { opened(.moduleEditor) } }
    }
    /// The view that is being named, new or old.
    var viewBeingSaved: ViewDraft? {
        didSet { if viewBeingSaved != nil { opened(.savedView) } }
    }
    var viewPendingDeletion: SavedView? {
        didSet { if viewPendingDeletion != nil { opened(.viewDeletion) } }
    }
    /// The new version whose notes are open.
    var versionBeingRead: NewVersion? {
        didSet { if versionBeingRead != nil { opened(.whatsNew) } }
    }
    /// Whether a newer Mugen is out, as last seen (`AppModel+Updates.swift`).
    var update: UpdateState?
    var isCheckingForUpdate = false
    var updateProblem: String?
    @ObservationIgnored var isPretendingUpdate = false
    var isFilteringByWords = false {
        didSet { if isFilteringByWords { opened(.filterWords) } }
    }
    var isCreatingModule = false {
        didSet { if isCreatingModule { opened(.newModule) } }
    }
    /// The project whose way to GitHub is open: connecting, its repository, or the issues to import.
    var gitHubProject: Project? {
        didSet {
            guard gitHubProject != nil else { return }
            isAddingFromGitHub = false
            opened(.gitHub)
        }
    }
    /// The same sheet without a project: one is made of the repository that is chosen.
    var isAddingFromGitHub = false {
        didSet {
            guard isAddingFromGitHub else { return }
            gitHubProject = nil
            opened(.gitHub)
        }
    }
    var taskStartingWork: TaskItem? {
        didSet { if taskStartingWork != nil { opened(.startWork) } }
    }
    /// The task an agent is about to start on, once the person has read the brief.
    var taskStartingAgent: TaskItem? {
        didSet { if taskStartingAgent != nil { opened(.startAgent) } }
    }
    var runBeingReviewed: AgentRun? {
        didSet { if runBeingReviewed != nil { opened(.reviewAgent) } }
    }
    var runBeingStopped: AgentRun? {
        didSet { if runBeingStopped != nil { opened(.stopAgent) } }
    }
    /// Work items of one project whose brief is shown before they join the agents' queue.
    var tasksBeingQueued: [TaskItem]? {
        didSet { if tasksBeingQueued != nil { opened(.queueTasks) } }
    }
    var isSettingQueueLimits = false {
        didSet { if isSettingQueueLimits { opened(.queueLimits) } }
    }
    var isSettingUsageLimits = false {
        didSet { if isSettingUsageLimits { opened(.usageLimits) } }
    }
    /// The GitHub sheet was opened to add every open issue, rather than to choose some.
    @ObservationIgnored var addsAllIssues = false
    /// The task whose issue on GitHub is about to be made, once the person agrees.
    var taskBecomingIssue: TaskItem? {
        didSet { if taskBecomingIssue != nil { opened(.gitHubIssue) } }
    }
    /// Someone has the issue on GitHub that the person here wants to take.
    var joining: JoinQuestion? {
        didSet { if joining != nil { opened(.joinIssue) } }
    }
    /// The work item whose title and notes are to replace its issue's, once that is confirmed.
    var taskSendingWords: TaskItem? {
        didSet { if taskSendingWords != nil { opened(.sendWords) } }
    }
    /// The work item to assign once the person at this Mac has said their name.
    var taskWaitingForName: TaskItem? {
        didSet { if taskWaitingForName != nil { opened(.name) } }
    }
    /// What Sync Now did, when it was asked for from the menu bar or ⌘K.
    var gitHubNotice: String? {
        didSet { if gitHubNotice != nil { opened(.gitHubNotice) } }
    }
    /// Sharing, inviting, letting in, joining, leaving, or two people's versions of one field.
    var sharingSheet: SharingSheet? {
        didSet { if sharingSheet != nil { opened(.sharing) } }
    }
    /// The line being typed in Quick Add (`AppModel+QuickAdd.swift`).
    var quickAdd: QuickAdd? {
        didSet {
            if let quickAdd, !quickAdd.isFromAnyApp { opened(.quickAdd) }
            quickAddHost?.show(quickAdd)
        }
    }
    /// Shows Quick Add in its panel. Unit tests have none.
    @ObservationIgnored var quickAddHost: QuickAddHost?
    let quickAddShortcut = GlobalShortcut()
    /// Mugen's item in the menu bar. Unit tests have none.
    @ObservationIgnored var menuBarItem: MenuBarItem?
    var errorMessage: String?

    init(store: ProjectStore, storePath: String, defaults: UserDefaults) {
        self.store = store
        self.storePath = storePath
        self.defaults = defaults
        connectorHub = ConnectorHub(store: store, storePath: storePath)
        gitHub = GitHubModel(store: store, storePath: storePath)
        agents = AgentModel(store: store, storePath: storePath)
        webImages = WebImages(store: store, storePath: storePath)
        sharing = SharingModel(store: store, storePath: storePath)
        projects = attempt { try store.projects(includeArchived: false) } ?? []
        lastSpaceID = defaults.string(forKey: SettingKey.lastProjectID)
        if defaults.choice(SettingKey.launchPage, default: LaunchPage.lastProject) == .lastProject,
           let lastProject = defaults.string(forKey: SettingKey.lastProjectID),
           projects.contains(where: { $0.id == lastProject }) {
            destination = .project(lastProject)
        }
        reload()
        reloadConnectors()
        runsConnectors = connectorHub.start()
        // Connectors are programs of their own: stop them with the app, `always` ones included.
        let hub = connectorHub
        NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification, object: nil, queue: nil
        ) { _ in hub.stop() }
        for (name, isInFront) in [(NSApplication.didBecomeActiveNotification, true), (NSApplication.didResignActiveNotification, false)] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.isInFrontChanged(isInFront) }
            }
        }
        // `kill`, logout, or Ctrl-C end the app without that notice: stop them on those signals too.
        for number in [SIGTERM, SIGINT, SIGHUP] {
            signal(number, SIG_IGN)
            let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
            source.setEventHandler {
                hub.stop()
                exit(0)
            }
            source.resume()
            signalSources.append(source)
        }
        watchOutsideChanges()
    }

    /// Reads the connectors again: their settings, last runs, and what is running now.
    func reloadConnectors() {
        seenConnectorGeneration = connectorHub.generation()
        connectors = attempt { try connectorHub.list() } ?? connectors
        offerConnectorQuestion()
        SettingEntry.connectorEntries = connectors.flatMap { connector in
            [SettingEntry(id: SettingEntry.connectorID(connector.id, ""), pane: .connectors, title: connector.name,
                          keywords: "connector sync integration " + connector.id)]
                + connector.settings.map { field in
                    SettingEntry(id: SettingEntry.connectorID(connector.id, field.key), pane: .connectors,
                                 title: field.label, section: connector.name, keywords: connector.id + " " + field.key)
                }
        }
    }

    @ObservationIgnored private var seenDataVersion: Int64 = 0
    /// The tiles' turns of the last project shown, and what they were worked out from (`tileTurns(for:)`).
    @ObservationIgnored var tileTurnsCache: (key: Int, turns: TileTurns)?

    /// The `openboard` command and agents write to the same store. Once a second, if another connection
    /// committed since the last look, reload, unless a card is being dragged or a title edited; those
    /// pick the change up on the next tick.
    private func watchOutsideChanges() {
        seenDataVersion = (try? store.dataVersion()) ?? 0
        Task { [weak self] in
            var ticks = 0
            var servedAt = -5
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard let self else { return }
                // Soon after the start, and within a minute of waking up.
                ticks += 1
                if ticks % 60 == 2 {
                    self.tellReminders()
                    self.tellUsage()
                    self.lookForUpdate()
                }
                if self.connectorHub.generation() != self.seenConnectorGeneration { self.reloadConnectors() }
                // Do not wait on the store mutex while a drop is animating/persisting.
                guard self.dragging == nil, self.renamingTaskID == nil, self.projectDraft == nil else { continue }
                if ticks - servedAt >= 5 {
                    servedAt = ticks
                    self.agents.serveQueue()
                }
                self.agents.watchRuns()
                if self.sharing.isOutOfDate { self.sharing.reload() }
                guard let version = try? self.store.dataVersion(), version != self.seenDataVersion else { continue }
                self.seenDataVersion = version
                // Archived items may have changed too, which the tiles' turns count.
                self.tileTurnsCache = nil
                self.reload()
            }
        }
    }

    var selectedProject: Project? {
        guard case .project(let id) = destination else { return nil }
        return projects.first { $0.id == id }
    }

    /// The project whose page the sidebar shows, like the current Space in Arc. Home keeps the last one.
    var spaceID: String? {
        if case .project(let id) = destination { return id }
        if let lastSpaceID, projects.contains(where: { $0.id == lastSpaceID }) { return lastSpaceID }
        return projects.first?.id
    }

    var spaceProject: Project? {
        spaceID.flatMap(project(withID:))
    }

    /// The task panel shows beside the page while a work item is selected on the Board tab.
    var showsInspector: Bool {
        guard case .project = destination else { return selectedTask != nil }
        return (projectTab == .workItems || projectTab == .overview) && selectedTask != nil
    }

    func history(of task: TaskItem) -> [TaskChange] {
        (try? store.taskHistory(taskId: task.id)) ?? []
    }

    var selectedTask: TaskItem? {
        tasks.first { $0.id == selectedTaskID }
    }

    var backlogLane: Lane? {
        lanes.first { $0.status == .backlog }
    }

    var boardLanes: [Lane] {
        lanes.filter { $0.status != .backlog }
    }

    func tasks(in lane: Lane) -> [TaskItem] {
        tasksByLane[lane.id] ?? []
    }

    /// The lane's tasks that pass the filters; Done lanes also hide tasks finished before `doneCutoff`.
    func visibleTasks(in lane: Lane, doneCutoff: Int64? = nil, showsSubtasks: Bool = true) -> [TaskItem] {
        tasks(in: lane).filter { task in
            guard matchesFilters(task), showsSubtasks || !isOnParentOnly(task) else { return false }
            guard lane.status == .done, let doneCutoff, let completedAt = task.completedAt else { return true }
            return completedAt >= doneCutoff
        }
    }

    func project(of task: TaskItem) -> Project? {
        projects.first { $0.id == task.projectId }
    }

    func project(withID id: String) -> Project? {
        if id == SpacePager.draftID { return projectDraft }
        return projects.first { $0.id == id }
    }

    func identifier(of task: TaskItem) -> String {
        "\(project(of: task)?.key ?? "")-\(task.number)"
    }

    func lanes(forProject projectID: String) -> [Lane] {
        if projectID == selectedProject?.id { return lanes }
        _ = storeRevision
        return attempt { try store.lanes(projectId: projectID) } ?? []
    }

    func labels(forProject projectID: String) -> [TaskLabel] {
        if projectID == selectedProject?.id { return labels }
        _ = storeRevision
        return attempt { try store.labels(projectId: projectID) } ?? []
    }


    func tasks(forProject projectID: String) -> [TaskItem] {
        if projectID == selectedProject?.id { return tasks }
        _ = storeRevision
        return attempt { try store.tasks(projectId: projectID) } ?? []
    }

    func pins(forProject projectID: String) -> [Pin] {
        pinsByProject[projectID] ?? []
    }

    func pin(_ kind: PinKind, _ itemID: String) {
        attempt { try store.pinItem(kind: kind, itemId: itemID) }
        reloadPins()
    }

    func unpin(_ kind: PinKind, _ itemID: String) {
        attempt { try store.unpinItem(kind: kind, itemId: itemID) }
        reloadPins()
    }

    func movePin(_ pinID: String, to index: Int) {
        attempt { try store.movePin(id: pinID, index: UInt32(max(0, index))) }
        reloadPins()
    }

    /// Deleting a task or module drops its pin in the store, so this runs after every reload.
    func reloadPins() {
        var loaded: [String: [Pin]] = [:]
        for project in projects {
            let pins = (try? store.pins(projectId: project.id)) ?? []
            if !pins.isEmpty { loaded[project.id] = pins }
        }
        if loaded != pinsByProject { pinsByProject = loaded }
    }

    func modules(forProject projectID: String) -> [Module] {
        if projectID == selectedProject?.id { return modules }
        _ = storeRevision
        return attempt { try store.modules(projectId: projectID) } ?? []
    }

    func labels(of task: TaskItem) -> [TaskLabel] {
        let available = labels(forProject: task.projectId)
        return task.labelIds.compactMap { id in available.first { $0.id == id } }
    }

    func module(of task: TaskItem) -> Module? {
        task.moduleId.flatMap { id in modules(forProject: task.projectId).first { $0.id == id } }
    }

    func tasks(withLabel label: TaskLabel) -> [TaskItem] {
        tasks.filter { $0.labelIds.contains(label.id) }
    }

    func tasks(inModule module: Module) -> [TaskItem] {
        tasks.filter { $0.moduleId == module.id }
    }

    func reload() {
        projects = attempt { try store.projects(includeArchived: false) } ?? []
        reloadPins()
        reloadUpdate()
        if case .project(let id) = destination, !projects.contains(where: { $0.id == id }) {
            destination = .home
        }
        if let id = homeFilter.projectID, !projects.contains(where: { $0.id == id }) { homeFilter.projectID = nil }
        reloadTasks()
    }

    func reloadTasks() {
        taskRevision &+= 1
        storeRevision &+= 1
        switch destination {
        case .project(let id):
            lanes = attempt { try store.lanes(projectId: id) } ?? []
            labels = attempt { try store.labels(projectId: id) } ?? []
            modules = attempt { try store.modules(projectId: id) } ?? []
            tasks = attempt { try store.tasks(projectId: id) } ?? []
            blockedTaskIDs = Set(attempt { try store.blockedTaskIds(projectId: id) } ?? [])
        case .home, .agents, .inbox, .view, nil:
            lanes = []
            labels = []
            modules = []
            tasks = projects.flatMap { project in attempt { try store.tasks(projectId: project.id) } ?? [] }
            blockedTaskIDs = Set(attempt { try store.blockedTaskIds(projectId: nil) } ?? [])
        }
        gitHub.reload(projects: projects.map(\.id), shown: selectedProject.map { [$0.id] } ?? projects.map(\.id), store: store)
        agents.reloadRuns()
        sharing.reload()
        reloadPeople()
        let shownViews = attempt { try store.views(projectId: selectedProject?.id) } ?? []
        if shownViews != views { views = shownViews }
        dropStaleFilters()
        reloadPassing()
        tasksByLane = Dictionary(grouping: tasks, by: \.laneId)
        if let selectedTaskID, !tasks.contains(where: { $0.id == selectedTaskID }) {
            self.selectedTaskID = nil
        }
        reloadParents()
        reloadInbox()
        reloadNews()
    }

    private func reloadParents() {
        let before = waitingParents
        waitingParents = attempt { try store.waitingParents() } ?? []
        if !before.isEmpty, let first = (attempt { try store.partsFinished(waitingBefore: before) } ?? []).first { partsDone = first }
        // Finished or gone meanwhile, or a subtask is open again.
        if let shown = partsDone, waitingParents.contains(shown.id) || tasks.first(where: { $0.id == shown.id }).map({ $0.status == .done }) ?? true { partsDone = nil }
    }

    func reloadPeople() {
        let everyone = attempt { try store.members(projectId: nil) } ?? []
        if everyone != people { people = everyone }
        if let saved = attempt({ try store.profile() }), saved != profile { profile = saved }
    }

    /// Takes what was deleted since out of the filter. An open view keeps its filter: without the label
    /// it was about it would show everything.
    private func dropStaleFilters() {
        guard hasActiveFilters, openView == nil else { return }
        labelFilter = labelFilter.filter { id in labels.contains { $0.id == id } }
        modulesFilter = modulesFilter.filter { id in modules.contains { $0.id == id } }
        let here = Set(people.filter { $0.projectId == selectedProject?.id && $0.state == .active }.map(\.id))
        personFilter = personFilter.filter { $0.isEmpty || $0 == "me" || here.contains($0) }
    }

    /// Opens a task from anywhere (Home, search): its project's work items, with the task in the inspector.
    func open(_ task: TaskItem) {
        destination = .project(task.projectId)
        projectTab = .workItems
        clearFilters()
        selectedTaskID = task.id
        // Its card shows, so a folded lane opens.
        if let lane = lanes.first(where: { $0.id == task.laneId }), isFolded(lane) {
            setFolded(false, lanes: [lane], reopensField: false)
        }
    }

    // MARK: Filters

    var hasActiveFilters: Bool { filter != .none }

    func clearFilters() { filter = .none }

    func matchesFilters(_ task: TaskItem) -> Bool {
        passingTaskIDs?.contains(task.id) ?? true
    }

    private func reloadPassing() {
        guard hasActiveFilters, let project = selectedProject else {
            if passingTaskIDs != nil { passingTaskIDs = nil }
            return
        }
        passingTaskIDs = Set(attempt { try store.filterTasks(projectId: project.id, filter: filter) } ?? [])
    }

    /// The view that is open: its filter is on, or its page shows.
    var openView: SavedView? {
        if case .view(let id) = destination { return views.first { $0.id == id } }
        guard hasActiveFilters, projectTab == .workItems, selectedProject != nil else { return nil }
        return views.first { $0.projectId != nil && isSameFilter(one: $0.filter, other: filter) }
    }

    /// Shows the work items of one module or label.
    func showWorkItems(module: Module? = nil, label: TaskLabel? = nil) {
        clearFilters()
        moduleFilter = module?.id
        if let label { labelFilter = [label.id] }
        projectTab = .workItems
    }

    // MARK: Search

    func search(_ query: String) -> [TaskItem] {
        searchAll(query).tasks
    }

    /// Projects, work items, and modules across every active project. See `search.rs`.
    func searchAll(_ query: String) -> SearchResults {
        attempt { try store.search(query: query, limit: 40) }
            ?? SearchResults(projects: [], tasks: [], modules: [])
    }

    // MARK: Local updates
    // The loaded arrays are only written here and in `reload`, so the board's lane index stays in step.

    /// Shows a changed project (a theme preview) without saving it.
    func replaceLocally(_ project: Project) {
        guard let index = projects.firstIndex(where: { $0.id == project.id }) else { return }
        projects[index] = project
    }

    /// Takes the project order the store returned after a move.
    func replaceProjectsLocally(_ projects: [Project]) {
        self.projects = projects
    }

    /// Takes a saved task back from the store.
    func replaceLocally(_ task: TaskItem, at index: Int) {
        let statusChanged = tasks[index].status != task.status
        taskRevision &+= 1
        tasks[index] = task
        tasksByLane = Dictionary(grouping: tasks, by: \.laneId)
        if statusChanged {
            reloadBlockedTaskIDs()
        }
        reloadPassing()
    }

    private func reloadBlockedTaskIDs() {
        let projectID = if case .project(let id) = destination { id } else { String?.none }
        blockedTaskIDs = Set(attempt { try store.blockedTaskIds(projectId: projectID) } ?? [])
    }

    /// Publish only the fields owned by a move. Preserve any title/label edits made while the
    /// write was in flight, and leave a different project's currently loaded board alone.
    func acceptBoardMove(_ result: BoardMoveResult, ifUnchangedSince revision: UInt64) {
        // A concurrent edit or navigation may have changed ordering after this write began.
        // Only that exceptional path needs an authoritative reload, after the worker has finished.
        guard taskRevision == revision, let destination = result.destination else { reloadTasks(); return }
        let saved = result.task
        guard let taskIndex = tasks.firstIndex(where: { $0.id == saved.id }) else { return }
        taskRevision &+= 1
        var moved = tasks[taskIndex]
        if saved.status == .done, moved.repeatRule != nil { reloadTasks(); return }
        let statusChanged = moved.status != saved.status
        moved.laneId = saved.laneId
        moved.status = saved.status
        moved.completedAt = saved.completedAt
        if let change = result.swimlaneChange {
            switch change {
            case .module: moved.moduleId = saved.moduleId
            case .priority: moved.priority = saved.priority
            case .label: moved.labelIds = saved.labelIds
            }
        }
        let ranks = Dictionary(uniqueKeysWithValues: destination.map { ($0.id, $0.sortOrder) })
        tasks[taskIndex] = moved
        for i in tasks.indices {
            if let rank = ranks[tasks[i].id] { tasks[i].sortOrder = rank }
        }
        tasks.sort { $0.sortOrder < $1.sortOrder }
        tasksByLane = Dictionary(grouping: tasks, by: \.laneId)
        if let blockedIDs = result.blockedIDs {
            blockedTaskIDs = blockedIDs
        } else if statusChanged {
            reloadBlockedTaskIDs()
        }
        if statusChanged { reloadParents() }
        reloadPassing()
    }

    // MARK: One thing open at a time

    enum Presentation {
        case commit, search, newTask, addLink, themeEditor, iconEditor, manageProjects, archive, projectSettings
        case projectDeletion, labelDeletion, laneRename, laneDeletion, taskDeletion, openSubtasks, commentDeletion, moduleEditor, newModule, projectList
        case connectorQuestion, gitHub, startWork, startAgent, reviewAgent, stopAgent, queueTasks, queueLimits, usageLimits, gitHubIssue, gitHubNotice, joinIssue, sendWords
        case name, sharing, savedView, viewDeletion, filterWords, whatsNew, planning, quickAdd
    }

    @ObservationIgnored private var isClosingPresentations = false

    /// Closes everything that's open over the window except `kept`, which just opened. (An error
    /// alert isn't closed: it reports something that already happened.)
    private func opened(_ kept: Presentation) {
        guard !isClosingPresentations else { return }
        isClosingPresentations = true
        defer { isClosingPresentations = false }
        if kept != .commit { commitBeingViewed = nil }
        if kept != .search { isSearching = false }
        if kept != .newTask { taskDraft = nil }
        if kept != .addLink { taskAddingLink = nil }
        if kept != .themeEditor { themeEditorProjectID = nil }
        if kept != .iconEditor { iconEditorProjectID = nil }
        if kept != .manageProjects { isManagingProjects = false }
        if kept != .archive { archiveProjectID = nil }
        if kept != .projectSettings { projectBeingEdited = nil }
        if kept != .projectDeletion { projectPendingDeletion = nil }
        if kept != .labelDeletion { labelPendingDeletion = nil }
        if kept != .laneRename { laneBeingRenamed = nil }
        if kept != .laneDeletion { lanePendingDeletion = nil }
        if kept != .taskDeletion { taskPendingDeletion = nil }
        if kept != .openSubtasks { subtasksAsking = nil }
        if kept != .commentDeletion { commentPendingDeletion = nil }
        if kept != .moduleEditor { moduleBeingEdited = nil }
        if kept != .newModule { isCreatingModule = false }
        if kept != .projectList { isShowingProjectList = false }
        if kept != .connectorQuestion { connectorAsking = nil }
        if kept != .gitHub {
            gitHubProject = nil
            isAddingFromGitHub = false
        }
        if kept != .startWork { taskStartingWork = nil }
        if kept != .startAgent { taskStartingAgent = nil }
        if kept != .reviewAgent { runBeingReviewed = nil }
        if kept != .stopAgent { runBeingStopped = nil }
        if kept != .queueTasks { tasksBeingQueued = nil }
        if kept != .queueLimits { isSettingQueueLimits = false }
        if kept != .usageLimits { isSettingUsageLimits = false }
        if kept != .gitHubIssue { taskBecomingIssue = nil }
        if kept != .gitHubNotice { gitHubNotice = nil }
        if kept != .joinIssue { joining = nil }
        if kept != .sendWords { taskSendingWords = nil }
        if kept != .name { taskWaitingForName = nil }
        if kept != .sharing { sharingSheet = nil }
        if kept != .savedView { viewBeingSaved = nil }
        if kept != .viewDeletion { viewPendingDeletion = nil }
        if kept != .filterWords { isFilteringByWords = false }
        if kept != .whatsNew { versionBeingRead = nil }
        if kept != .planning { showsPlanning = false }
        if kept != .quickAdd, quickAdd != nil { quickAdd = nil }
    }

    /// Something is open over the window (a sheet, a prompt, search), so a question waits its turn
    /// rather than closing it.
    var isPresentingSomething: Bool {
        commitBeingViewed != nil || isSearching || taskDraft != nil || themeEditorProjectID != nil
            || iconEditorProjectID != nil || isManagingProjects || archiveProjectID != nil || projectBeingEdited != nil
            || projectPendingDeletion != nil || labelPendingDeletion != nil || laneBeingRenamed != nil || lanePendingDeletion != nil
            || taskPendingDeletion != nil || subtasksAsking != nil || commentPendingDeletion != nil || moduleBeingEdited != nil || isCreatingModule || isShowingProjectList
            || connectorAsking != nil || gitHubProject != nil || isAddingFromGitHub || taskStartingWork != nil || taskStartingAgent != nil
            || runBeingReviewed != nil || runBeingStopped != nil || tasksBeingQueued != nil || isSettingQueueLimits || isSettingUsageLimits || taskBecomingIssue != nil || gitHubNotice != nil || joining != nil || taskSendingWords != nil || taskWaitingForName != nil
            || sharingSheet != nil || viewBeingSaved != nil || viewPendingDeletion != nil || isFilteringByWords || showsPlanning || quickAdd != nil || errorMessage != nil
    }

    /// Runs a store call. A failure is shown to the user (`errorMessage`) and returns nil, so callers
    /// only handle success. Internal, not private: the `AppModel+…` files use it too.
    @discardableResult
    func attempt<T>(_ operation: () throws -> T) -> T? {
        do {
            return try operation()
        } catch {
            errorMessage = error.userMessage
            return nil
        }
    }
}
