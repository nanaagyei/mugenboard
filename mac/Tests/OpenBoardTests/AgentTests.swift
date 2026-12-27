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
                     endedAt: nil, summary: "", note: "", isRunning: false, needsYou: false, canResume: false, checks: .none)
        }
        let runs = [run("old", .stopped, at: 1), run("new", .review, at: 2)]
        XCTAssertEqual(AgentModel.current(in: runs, on: task)?.id, "new")
        XCTAssertEqual(AgentModel.newestFirst(runs, on: task.id).map(\.id), ["new", "old"])
        task = try store.claimTask(id: task.id, agent: "codex", claim: nil, force: false)
        XCTAssertNil(AgentModel.current(in: runs, on: task))
    }
}
