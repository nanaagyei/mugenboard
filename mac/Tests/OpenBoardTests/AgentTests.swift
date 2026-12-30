import OpenBoardCore
import XCTest
@testable import OpenBoard

final class AgentTests: XCTestCase {
    @MainActor func testEachLineIsOneArgumentAsTyped() {
        var draft = AgentDraft()
        XCTAssertFalse(draft.isComplete)
        draft.name = "My Agent"
        draft.program = "/opt/my tools/agent"
        draft.open = "--message\n\n  {brief} \n"
        XCTAssertTrue(draft.isComplete)
        XCTAssertEqual(draft.profile.open, ["--message", "{brief}"])
        XCTAssertEqual(draft.profile.program, "/opt/my tools/agent")
        XCTAssertTrue(draft.profile.resume.isEmpty)
    }

    @MainActor func testAProjectUsesItsOwnAgentUntilItIsRemoved() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Website")
        let agents = AgentModel(store: store, storePath: ":memory:")
        var draft = AgentDraft()
        draft.name = "My Agent"
        draft.program = "my-agent"
        let saved = try agents.hub.saveProfile(profile: draft.profile)
        XCTAssertEqual(saved.id, "my-agent")
        agents.setDefault("claude")
        agents.setAgent("my-agent", of: project.id)
        XCTAssertEqual(agents.name(of: agents.defaultID), "Claude Code")
        XCTAssertEqual(agents.agent(of: project.id), "my-agent")
        agents.remove(AgentTool(
            id: "my-agent", name: "My Agent", state: .missing, version: "", program: "my-agent", problem: "",
            isCustom: true))
        XCTAssertNil(agents.problem)
        XCTAssertNil(agents.agent(of: project.id))
        XCTAssertFalse(agents.offersStart, "it's off until someone turns it on")
        agents.setOffersStart(true)
        agents.setTerminal(" iTerm ")
        agents.setBriefLines("Use tabs.", of: project.id)
        XCTAssertTrue(agents.offersStart)
        XCTAssertEqual(agents.terminal, "iTerm")
        XCTAssertEqual(agents.briefLines(of: project.id), "Use tabs.")
        agents.setCheckLines("cargo test\n\n cargo clippy ", of: project.id)
        XCTAssertEqual(agents.checkLines(of: project.id), "cargo test\ncargo clippy")
        agents.setDefault("nobody")
        XCTAssertNotNil(agents.problem)
        XCTAssertEqual(agents.defaultID, "claude", "a refused choice changes nothing")
    }

    @MainActor func testTimeIsToldInOneUnit() {
        let told = [-5, 0, 60, 3599, 3600, 86_399, 172_800].map { AgentRun.span($0) }
        XCTAssertEqual(told, ["under a minute", "under a minute", "1 min", "59 min", "1 h", "23 h", "2 d"])
    }

    @MainActor func testACardShowsTheNewestRunUnlessAnotherAgentHasTheItem() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Website")
        let lane = try store.lanes(projectId: project.id)[1]
        var task = try store.createTask(laneId: lane.id, title: "Header", atTop: false)
        XCTAssertNil(AgentModel.current(in: [], on: task))
        func run(_ id: String, _ state: AgentRunState, at: Int64) -> AgentRun {
            AgentRun(id: id, taskId: task.id, agent: "claude", state: state, branch: "", folder: "", startedAt: at,
                     endedAt: nil, summary: "", note: "", isRunning: false, needsYou: false, canResume: false, checks: .none, usage: "")
        }
        let runs = [run("old", .stopped, at: 1), run("new", .review, at: 2)]
        XCTAssertEqual(AgentModel.current(in: runs, on: task)?.id, "new")
        XCTAssertEqual(AgentModel.newestFirst(runs, on: task.id).map(\.id), ["new", "old"])
        task = try store.claimTask(id: task.id, agent: "codex", claim: nil, force: false)
        XCTAssertNil(AgentModel.current(in: runs, on: task))
    }

    @MainActor func testTheWeekSaysHowFarItsLimitsAreUsedUp() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let agents = AgentModel(store: store, storePath: ":memory:")
        agents.reloadUsage()
        XCTAssertEqual(agents.usage?.limitsText, "No weekly limits")
        XCTAssertEqual(agents.usage?.isEmpty, true)
        try store.setAgentUsageLimits(limits: UsageLimits(tokens: nil, hours: 5))
        agents.reloadUsage()
        XCTAssertEqual(agents.usage?.limitsText, "under a minute of 5 h for the queue")
        XCTAssertEqual(agents.usage?.isEmpty, false)
        XCTAssertThrowsError(try store.setAgentUsageLimits(limits: UsageLimits(tokens: 1, hours: nil)))
    }

    @MainActor func testAnEmptyLimitIsNone() {
        XCTAssertEqual(["", " ", "5", "1,000 000", "2.5", "lots"].map { TypedLimit($0).number }, [nil, nil, 5, 1_000_000, nil, nil])
        XCTAssertEqual(["", " ", "5", "1,000 000", "2.5", "lots"].map { TypedLimit($0).isReadable }, [true, true, true, true, false, false])
    }

    @MainActor func testTypedQueueLimitsAreWholeNumbers() {
        let limits = AgentQueueLimits.typed(atOnce: " 3", minutes: "30", tries: "0")
        XCTAssertEqual(limits, AgentQueueLimits(atOnce: 3, minutes: 30, tries: 0))
        for wrong in ["", "2.5", "lots"] {
            XCTAssertNil(AgentQueueLimits.typed(atOnce: "3", minutes: wrong, tries: "0"))
        }
    }

    @MainActor func testTheQueueSaysHowItStands() {
        func queue(_ isGoing: Bool, paused: String = "", _ states: [AgentQueueState]) -> AgentQueue {
            AgentQueue(isGoing: isGoing, paused: paused, isServed: true, limits: AgentQueueLimits(atOnce: 2, minutes: 45, tries: 1),
                       items: states.map {
                           AgentQueueItem(taskId: "", agent: "claude", state: $0, why: "", warning: "", tries: 0, since: 0)
                       })
        }
        XCTAssertEqual(queue(true, [.working, .checking, .waiting]).status, "Going, 2 at work")
        XCTAssertEqual(queue(true, [.waiting]).status, "Going")
        XCTAssertEqual(queue(true, [.review, .needsYou]).status, "Nothing left to start")
        XCTAssertEqual(queue(false, [.starting]).status, "Paused, 1 at work")
        XCTAssertEqual(queue(false, paused: "Mugen was closed.", [.waiting]).status, "Paused. Mugen was closed.")
        XCTAssertEqual(queue(true, []).limits.text, "Up to 2 at once, 45 minutes each, one more try when checks fail.")
    }

    @MainActor func testWhatChangedInTheTaskStartsTheComment() {
        func review(_ lines: [AgentDiffLine]) -> AgentReview {
            AgentReview(runId: "", taskId: "", agent: "", branch: "", folder: "", summary: "", files: [], checks: [],
                        changedChecks: [], uncommitted: 0, taskChanges: lines, message: "")
        }
        XCTAssertEqual(review([]).changesAsComment, "")
        XCTAssertEqual(
            review([AgentDiffLine(kind: .removed, number: 0, text: "Red tiles"),
                    AgentDiffLine(kind: .added, number: 0, text: "Blue tiles")]).changesAsComment,
            "The task changed while you worked:\n- Not any more: Red tiles\n- New: Blue tiles\n")
    }

    /// Against the real core and a Git folder. The queue isn't let go, so no agent starts.
    @MainActor func testTasksAreLinedUpMovedAndTakenOut() throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: "mugen-queue-\(UUID().uuidString)")
        let site = folder.appending(path: "site")
        try FileManager.default.createDirectory(at: site, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let git = Process()
        git.executableURL = URL(filePath: "/usr/bin/git")
        git.arguments = ["init", "--quiet", site.path]
        try git.run()
        git.waitUntilExit()
        XCTAssertEqual(git.terminationStatus, 0)

        let path = folder.appending(path: "Mugen.sqlite").path
        let store = try ProjectStore.open(path: path)
        let project = try store.createProject(name: "Website")
        try store.setProjectRepository(projectId: project.id, path: site.path)
        let lane = try store.lanes(projectId: project.id)[1]
        let first = try store.createTask(laneId: lane.id, title: "Header", atTop: false)
        let second = try store.createTask(laneId: lane.id, title: "Footer", atTop: false)
        let agents = AgentModel(store: store, storePath: path)

        try agents.hub.queueAdd(taskIds: [first.id, second.id], agent: "claude")
        agents.reloadRuns()
        XCTAssertEqual(agents.queue.items.map(\.taskId), [first.id, second.id])
        XCTAssertFalse(agents.queue.isGoing)
        XCTAssertEqual(agents.queued(second.id)?.state, .waiting)
        try agents.hub.queueMove(taskId: second.id, index: 0)
        agents.reloadQueue()
        XCTAssertEqual(agents.queue.items.map(\.taskId), [second.id, first.id])
        try agents.hub.queueRemove(taskId: second.id)
        agents.serveQueue()
        agents.reloadQueue()
        XCTAssertEqual(agents.queue.items.map(\.taskId), [first.id])
        XCTAssertTrue(agents.queue.isServed)
    }
}
