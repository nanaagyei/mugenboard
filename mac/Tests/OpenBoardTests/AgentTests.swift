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
        agents.setDefault("nobody")
        XCTAssertNotNil(agents.problem)
        XCTAssertEqual(agents.defaultID, "claude", "a refused choice changes nothing")
    }
}
