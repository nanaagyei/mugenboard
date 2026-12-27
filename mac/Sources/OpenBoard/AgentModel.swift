import Foundation
import Observation
import OpenBoardCore

/// The AI tools on this Mac as the window shows them: which are installed, and which one projects
/// use. The rules live in the core (`AgentHub`). Looking starts each program to ask its version, so
/// it runs off the main thread, and only when a screen shows it.
@Observable
final class AgentModel {
    let hub: AgentHub
    private(set) var tools: [AgentTool] = []
    private(set) var profiles: [AgentProfile] = []
    private(set) var defaultID: String?
    private(set) var isLooking = false
    var problem: String?

    /// Counts the searches, so an answer that comes after a newer question is dropped.
    @ObservationIgnored private var asked = 0
    @ObservationIgnored private var isPretending = false

    init(store: ProjectStore) {
        hub = AgentHub(store: store)
    }

    /// Reads the names and the default, which takes no looking around.
    func reload() {
        if isPretending { return }
        profiles = (try? hub.profiles()) ?? []
        defaultID = (try? hub.defaultAgent()) ?? nil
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
