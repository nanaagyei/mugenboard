#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// Settings › Agents in snapshot runs, with made-up tools, so the pictures don't depend on what the
/// Mac has. Saves `settings-agents-found-*.png` and `settings-agents-none-*.png`.
extension SnapshotRunner {
    static func captureAgentSettings(model: AppModel, settings: NSWindow, mode: String, output: URL) async {
        model.defaults.set(SettingsTab.agents.rawValue, forKey: SettingKey.settingsTab)
        func tool(_ id: String, _ name: String, _ state: AgentToolState, _ version: String = "",
                  problem: String = "", isCustom: Bool = false) -> AgentTool {
            AgentTool(id: id, name: name, state: state, version: version, program: "/Users/ama/.local/bin/\(id)",
                      problem: problem, isCustom: isCustom)
        }
        let found = [
            tool("claude", "Claude Code", .installed, "2.1.358"),
            tool("codex", "Codex", .notWorking, problem: "It didn't answer within 3 seconds."),
            tool("opencode", "OpenCode", .installed, "2.6.6"),
            tool("gemini", "Gemini CLI", .missing),
            tool("aider", "Aider", .installed, isCustom: true),
        ]
        let none = found.prefix(4).map { tool($0.id, $0.name, .missing) }
        for (name, tools, chosen) in [("found", found, "claude"), ("none", none, nil)] as [(String, [AgentTool], String?)] {
            model.agents.pretend(tools: tools, defaultID: chosen)
            try? await Task.sleep(for: .milliseconds(600))
            capture(settings, to: output.appending(path: "settings-agents-\(name)-\(mode).png"))
        }
        model.agents.stopPretending()
    }
}
#endif
