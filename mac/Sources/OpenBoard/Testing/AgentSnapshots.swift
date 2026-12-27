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

    /// Made-up runs on the board, the Agents page, and the task panel. Saves `agent-runs-*.png` and
    /// logs an `AGENTS` line.
    static func captureAgentRuns(model: AppModel, window: NSWindow, output: URL) async {
        guard let project = model.projects.first else { return }
        model.destination = .project(project.id)
        model.projectTab = .workItems
        let tasks = model.tasks.filter { $0.status == .doing || $0.status == .todo }
        guard tasks.count >= 4 else { return log("AGENTS skipped: too few open items") }
        let now = Int64(Date.now.timeIntervalSince1970 * 1000), minute: Int64 = 60_000
        func run(_ index: Int, _ state: AgentRunState, _ minutes: Int64, ended: Int64? = nil, _ words: String) -> AgentRun {
            AgentRun(id: "run-\(index)", taskId: tasks[index].id, agent: "claude", state: state,
                     branch: "feat/\(index)-made-up-for-the-picture", folder: NSTemporaryDirectory(),
                     startedAt: now - minutes * minute, endedAt: ended.map { now - $0 * minute },
                     summary: ended == nil ? "" : words, note: ended == nil ? words : "",
                     isRunning: state == .working || state == .waiting,
                     needsYou: state != .working, canResume: state == .review || state == .lost)
        }
        model.agents.pretend(runs: [
            run(0, .waiting, 8, "Should the button say Donate or Give? I need this before I go on."),
            run(1, .review, 95, ended: 20, "Moved the colors to one file and checked both themes."),
            run(2, .lost, 200, ended: 150, "Claude Code ended with exit code 1."),
            run(3, .working, 12, "Read the header code. The menu wraps at 380 px; trying a smaller gap."),
        ], files: [
            AgentRunFile(path: "site/css/colors.css", change: .added),
            AgentRunFile(path: "site/index.html", change: .changed),
        ])
        press("j", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(600))
        let opened = model.destination == .agents
        if !opened { failures += 1 }
        log("\(opened ? "" : "FAIL ")AGENTS ⇧⌘J opened the page \(opened)")
        for (mode, appearance) in modes {
            NSApp.appearance = NSAppearance(named: appearance)
            model.destination = .agents
            try? await Task.sleep(for: .milliseconds(600))
            capture(window, to: output.appending(path: "agent-runs-page-\(mode).png"))
            model.open(tasks[1])
            model.agents.isAskedForRuns = true
            try? await Task.sleep(for: .milliseconds(800))
            capture(window, to: output.appending(path: "agent-runs-panel-\(mode).png"))
        }
        NSApp.appearance = nil
        model.selectedTaskID = nil
        model.agents.stopPretendingRuns()
    }
}
#endif
