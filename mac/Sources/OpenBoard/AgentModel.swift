import Foundation
import Observation
import OpenBoardCore

/// The AI tools on this Mac as the window shows them: which are installed, and which one projects
/// use. The rules live in the core (`AgentHub`). Looking starts each program to ask its version, so
/// it runs off the main thread, and only when a screen shows it.
@Observable
final class AgentModel {
    let hub: AgentHub
    private let store: ProjectStore
    private let storePath: String
    private(set) var tools: [AgentTool] = []
    private(set) var profiles: [AgentProfile] = []
    private(set) var defaultID: String?
    private(set) var isLooking = false
    /// The app that opens to run an agent; empty for the usual one.
    private(set) var terminal = ""
    /// Whether moving an item to In Progress asks about starting an agent.
    private(set) var offersStart = false
    var problem: String?
    /// Every start of an agent on this Mac, those that wait for the person first.
    private(set) var runs: [AgentRun] = []
    /// The tasks lined up for agents, in the person's order. The core decides what runs next.
    private(set) var queue = AgentQueue(
        isGoing: false, paused: "", isServed: false, limits: AgentQueueLimits(atOnce: 2, minutes: 45, tries: 1), items: [])
    /// What agents and planning helpers used this week.
    private(set) var usage: AgentUsage?
    /// The queue's agents are being ended.
    private(set) var isStoppingQueue = false
    /// Runs whose terminal is being opened again.
    private(set) var resuming: Set<String> = []
    /// Finished runs whose checks this window started, each once.
    @ObservationIgnored private var checked: Set<String> = []
    /// The Agents page opened an item for its Runs tab; the task panel takes this back.
    var isAskedForRuns = false

    /// Counts the searches, so an answer that comes after a newer question is dropped.
    @ObservationIgnored private var asked = 0
    @ObservationIgnored private var isPretending = false
    @ObservationIgnored private var madeUpFiles: [AgentRunFile]?
    @ObservationIgnored private var madeUpReview: (AgentReview, [AgentDiffLine])?

    init(store: ProjectStore, storePath: String) {
        hub = AgentHub(store: store)
        self.store = store
        self.storePath = storePath
        reload()
    }

    /// Reads the names and the default, which takes no looking around.
    func reload() {
        if isPretending { return }
        profiles = (try? hub.profiles()) ?? []
        defaultID = (try? hub.defaultAgent()) ?? nil
        terminal = (try? hub.terminal()) ?? ""
        offersStart = (try? hub.offersStart()) ?? false
    }

    /// Looks for every agent. `again` also asks the login shell where programs are.
    func look(again: Bool) async {
        if isPretending { return }
        reload()
        asked += 1
        let (round, hub) = (asked, hub)
        isLooking = true
        do {
            let found = try await offMain { try hub.find(again: again) }
            guard round == asked else { return }
            tools = found
            problem = nil
        } catch {
            guard round == asked else { return }
            problem = error.userMessage
        }
        isLooking = false
    }

    func setDefault(_ id: String?) {
        change { try hub.setDefaultAgent(id: id) }
    }

    func remove(_ tool: AgentTool) {
        change { try hub.removeProfile(id: tool.id) }
        if problem == nil { tools.removeAll { $0.id == tool.id } }
    }

    func agent(of projectID: String) -> String? {
        (try? hub.projectAgent(projectId: projectID)) ?? nil
    }

    func setAgent(_ id: String?, of projectID: String) {
        change { try hub.setProjectAgent(projectId: projectID, id: id) }
    }

    func setTerminal(_ name: String) {
        change { try hub.setTerminal(terminal: name) }
    }

    func setOffersStart(_ offers: Bool) {
        change { try hub.setOffersStart(offers: offers) }
    }

    func briefLines(of projectID: String) -> String {
        (try? hub.projectBrief(projectId: projectID)) ?? ""
    }

    func setBriefLines(_ lines: String, of projectID: String) {
        change { try hub.setProjectBrief(projectId: projectID, lines: lines) }
    }

    /// Makes the branch's folder and opens the terminal there with the agent. Only for something the
    /// person just did here. It fetches, so it runs off the main thread with a store of its own.
    func start(_ start: AgentStart) async throws {
        let path = storePath
        try await offMain { try AgentHub(store: ProjectStore.open(path: path)).start(start: start) }
    }

    // MARK: Runs

    func reloadRuns() {
        if madeUpFiles != nil { return }
        reloadQueue()
        reloadUsage()
        let found = (try? hub.runs(taskId: nil)) ?? []
        if found != runs { runs = found }
        for run in found where run.checks == .due {
            // One that can't run at all must not be tried each second.
            guard checked.insert("\(run.id) \(run.endedAt ?? 0) \(run.summary)").inserted else { continue }
            Task {
                try? await runChecks(of: run, byHand: false)
                reloadRuns()
            }
        }
    }

    /// An agent whose terminal was closed can't write that down, so while one runs this looks again.
    func watchRuns() {
        let changes = { (run: AgentRun) in
            run.isRunning || run.state == .starting || run.checks == .due || run.checks == .running
        }
        if queue.isGoing || queue.atWork > 0 || runs.contains(where: changes) { reloadRuns() }
    }

    // MARK: Queue

    func reloadQueue() {
        if madeUpFiles != nil { return }
        if let found = try? hub.queue(), found != queue { queue = found }
    }

    func reloadUsage() {
        if madeUpFiles != nil { return }
        if let found = try? store.agentUsage(day: nil), found != usage { usage = found }
    }

    /// Works on the queue as long as Mugen is open, unless another Mugen does. Asked every few seconds:
    /// one that can't now, in a store that is busy say, asks again.
    func serveQueue() {
        _ = try? hub.serveQueue()
    }

    func queued(_ taskID: String) -> AgentQueueItem? { queue.items.first { $0.taskId == taskID } }

    /// Pauses the queue and ends its agents at work with everything they started, which can take a moment.
    func stopQueue() async throws {
        guard !isStoppingQueue else { return }
        isStoppingQueue = true
        defer {
            isStoppingQueue = false
            reloadQueue()
        }
        let hub = hub
        try await offMain { try hub.queueStopAll() }
    }

    func runs(on taskID: String) -> [AgentRun] { Self.newestFirst(runs, on: taskID) }

    static func newestFirst(_ runs: [AgentRun], on taskID: String) -> [AgentRun] {
        runs.filter { $0.taskId == taskID }.sorted { $0.startedAt > $1.startedAt }
    }

    /// The item's newest run, while there is something to say about it.
    func current(on task: TaskItem) -> AgentRun? { Self.current(in: runs, on: task) }

    static func current(in runs: [AgentRun], on task: TaskItem) -> AgentRun? {
        guard let run = newestFirst(runs, on: task.id).first, run.state != .done, run.state != .stopped else { return nil }
        // Another agent may have the item by now, one that wasn't started from here.
        return task.agentSession.holds && task.agent != run.agent ? nil : run
    }

    func files(of run: AgentRun) async throws -> [AgentRunFile] {
        if let madeUpFiles { return madeUpFiles }
        let hub = hub, id = run.id
        return try await offMain { try hub.runFiles(runId: id) }
    }

    /// Opens a terminal where the agent goes on. Only for something the person just did here.
    func resume(_ run: AgentRun) async throws {
        guard resuming.insert(run.id).inserted else { return }
        defer { resuming.remove(run.id) }
        let path = storePath, id = run.id
        try await offMain { try AgentHub(store: ProjectStore.open(path: path)).resume(runId: id) }
    }

    /// Runs the project's checks in the run's folder, which can take minutes.
    func runChecks(of run: AgentRun, byHand: Bool) async throws {
        let path = storePath, id = run.id
        try await offMain { try AgentHub(store: ProjectStore.open(path: path)).runChecks(runId: id, byHand: byHand) }
    }

    func review(of run: AgentRun) async throws -> AgentReview {
        if let madeUpReview { return madeUpReview.0 }
        let path = storePath, id = run.id
        return try await offMain { try AgentHub(store: ProjectStore.open(path: path)).review(runId: id) }
    }

    func lines(of file: String, in run: AgentRun) async throws -> [AgentDiffLine] {
        if let madeUpReview { return madeUpReview.1 }
        let path = storePath, id = run.id
        return try await offMain { try AgentHub(store: ProjectStore.open(path: path)).reviewFile(runId: id, path: file) }
    }

    /// Accept, Ask for Changes, or Discard, with the run's id. Only for something the person just did here.
    func decide(on run: AgentRun, _ work: @escaping @Sendable (AgentHub, String) throws -> Void) async throws {
        let path = storePath, id = run.id
        try await offMain { try work(AgentHub(store: ProjectStore.open(path: path)), id) }
    }

    func checkLines(of projectID: String) -> String {
        (try? hub.projectChecks(projectId: projectID)) ?? ""
    }

    func setCheckLines(_ lines: String, of projectID: String) {
        change { try hub.setProjectChecks(projectId: projectID, lines: lines) }
    }

    /// "Claude Code", or nothing for an agent that is gone.
    func name(of id: String?) -> String? {
        profiles.first { $0.id == id }?.name
    }

    private func change(_ work: () throws -> Void) {
        do {
            try work()
            problem = nil
        } catch {
            problem = error.userMessage
        }
        reload()
    }

    #if TEST_TOOLS
    /// Made-up tools for the snapshots, so they don't depend on the Mac they run on.
    func pretend(tools: [AgentTool], defaultID: String?) {
        reload()
        isPretending = true
        self.tools = tools
        self.defaultID = defaultID
        problem = nil
        isLooking = false
    }

    /// Made-up runs, with these files in each.
    func pretend(runs: [AgentRun], files: [AgentRunFile]) {
        madeUpFiles = files
        self.runs = runs
    }

    func pretend(usage: AgentUsage) {
        self.usage = usage
    }

    func pretend(queue: AgentQueue) {
        self.queue = queue
    }

    func pretend(review: AgentReview, lines: [AgentDiffLine]) {
        madeUpReview = (review, lines)
    }

    func stopPretendingRuns() {
        madeUpFiles = nil
        madeUpReview = nil
        reloadRuns()
    }

    func stopPretending() {
        isPretending = false
        tools = []
        reload()
    }
    #endif
}

extension AgentTool {
    /// What its row says under the name.
    var status: String {
        switch state {
        case .installed: version.isEmpty ? "Installed" : "Installed, version \(version)"
        case .missing: "Not found on this Mac"
        case .notWorking: problem
        }
    }
}

/// A command of the person's own while it's being typed. Arguments are one per line, so nothing has
/// to be quoted.
struct AgentDraft {
    var name = ""
    var program = ""
    var open = "{brief}"
    var headless = ""
    var resume = ""
    var version = ""

    var isComplete: Bool {
        ![name, program].contains { $0.trimmingCharacters(in: .whitespaces).isEmpty }
    }

    var profile: AgentProfile {
        AgentProfile(
            id: "", name: name, program: program, version: Self.words(version), open: Self.words(open),
            headless: Self.words(headless), resume: Self.words(resume))
    }

    static func words(_ text: String) -> [String] {
        text.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
    }
}

extension AppModel {
    /// An agent can start on an open item no other agent holds, in a project with a local folder.
    func canStartAgent(_ task: TaskItem?) -> Bool {
        guard let task, task.status != .done, !task.agentSession.holds else { return false }
        return gitHub.projectsWithFolder.contains(task.projectId)
    }

    /// The item's run that waits for the person's review.
    func runToReview(_ task: TaskItem?) -> AgentRun? {
        guard let task, let run = agents.current(on: task), run.state == .review else { return nil }
        return run
    }

    func resumeAgent(_ run: AgentRun) {
        Task {
            do { try await agents.resume(run) } catch { errorMessage = error.userMessage }
            reload()
        }
    }

    func stopAgent(_ run: AgentRun) {
        attempt { try agents.hub.stop(runId: run.id) }
        reload()
    }

    /// After the person moved an item to In Progress: opens Start with Agent when they turned that on
    /// in Settings. It only asks; nothing starts by itself.
    func offerAgent(on task: TaskItem, was: TaskStatus?) {
        guard task.status == .doing, was != .doing, agents.offersStart, canStartAgent(task) else { return }
        Task {
            // The card is still on its way to its lane.
            try? await Task.sleep(for: .milliseconds(400))
            if !isPresentingSomething { taskStartingAgent = task }
        }
    }
}
