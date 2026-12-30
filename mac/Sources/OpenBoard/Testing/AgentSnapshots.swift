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

    /// Made-up runs and a queue on the board, the Agents page, and the task panel. Saves `agent-runs-*.png`,
    /// `agent-queue-*.png`, and `agent-review-*.png`, and logs `AGENTS` lines.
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
                     needsYou: state != .working, canResume: state == .review || state == .lost,
                     checks: state == .review ? .failed : .none,
                     usage: ended == nil ? "" : "Open for 1 h 5 min in all. Tokens not reported.")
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
        model.agents.pretend(review: AgentReview(
            runId: "run-1", taskId: tasks[1].id, agent: "claude", branch: "feat/1-made-up-for-the-picture",
            folder: NSTemporaryDirectory(), summary: "", files: [
                AgentReviewFile(path: "site/css/colors.css", change: .added, added: 24, removed: 0, skipped: ""),
                AgentReviewFile(path: "site/index.html", change: .changed, added: 2, removed: 1, skipped: ""),
                AgentReviewFile(path: "site/logo.png", change: .changed, added: 0, removed: 0, skipped: "Picture"),
            ], checks: [
                AgentCheck(command: "npm test", state: .passed, output: "12 tests passed", seconds: 9),
                AgentCheck(command: "npm run lint", state: .failed, output: "index.html: unused class", seconds: 2),
            ], changedChecks: ["package.json"], uncommitted: 2, taskChanges: [
                AgentDiffLine(kind: .removed, number: 0, text: "Keep the old red for links."),
                AgentDiffLine(kind: .added, number: 0, text: "Links are blue from now on."),
            ], message: "Move the colors"
        ), lines: [
            AgentDiffLine(kind: .gap, number: 11, text: ""),
            AgentDiffLine(kind: .same, number: 11, text: "<head>"),
            AgentDiffLine(kind: .removed, number: 12, text: "    <link rel=\"stylesheet\" href=\"page.css\">"),
            AgentDiffLine(kind: .added, number: 12, text: "    <link rel=\"stylesheet\" href=\"css/colors.css\">"),
            AgentDiffLine(kind: .added, number: 13, text: "    <link rel=\"stylesheet\" href=\"css/page.css\">"),
            AgentDiffLine(kind: .same, number: 14, text: "</head>"),
        ])
        func queued(_ index: Int, _ state: AgentQueueState, _ why: String = "", warning: String = "") -> AgentQueueItem {
            AgentQueueItem(taskId: tasks[index].id, agent: "claude", state: state, why: why, warning: warning, tries: 0, since: now)
        }
        model.agents.pretend(queue: AgentQueue(
            isGoing: true, paused: "", isServed: true, limits: AgentQueueLimits(atOnce: 2, minutes: 45, tries: 1),
            items: [
                queued(3, .working),
                queued(1, .review, warning: "Another run changes site/index.html too."),
                queued(0, .needsYou, "Its time was up."),
                queued(2, .waiting, "Waits for \(model.identifier(of: tasks[3]))."),
            ]))
        func used(_ name: String, _ minutes: Int64, _ tokens: Int64, _ words: String) -> UsageLine {
            UsageLine(name: name, minutes: minutes, requests: tokens > 0 ? 3 : 0, tokens: tokens, unreported: 0, words: words)
        }
        model.agents.pretend(usage: AgentUsage(
            week: "2026-12-28", byProject: [used(project.name, 138, 8400, "2 h 18 min · 8,400 tokens")],
            bySource: [
                used("claude", 102, 0, "1 h 42 min"), used("codex", 36, 0, "36 min"),
                used("Anthropic · claude-sonnet", 0, 8400, "8,400 tokens"),
            ], limits: UsageLimits(tokens: 10_000, hours: 2), limitedTokens: 8400, queueMinutes: 102,
            tokenWords: "8,400 of 10,000 tokens for planning helpers", hourWords: "1 h 42 min of 2 h for the queue", note: ""))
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
            model.isSidebarVisible = false
            try? await Task.sleep(for: .milliseconds(700))
            capture(window, to: output.appending(path: "agent-queue-no-sidebar-\(mode).png"))
            model.isSidebarVisible = true
            model.open(tasks[1])
            model.agents.isAskedForRuns = true
            try? await Task.sleep(for: .milliseconds(800))
            capture(window, to: output.appending(path: "agent-runs-panel-\(mode).png"))
        }
        NSApp.appearance = nil
        press("y", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(600))
        let isReviewing = model.runBeingReviewed != nil
        if !isReviewing { failures += 1 }
        log("\(isReviewing ? "" : "FAIL ")AGENTS ⇧⌘Y opened the review \(isReviewing)")
        model.runBeingReviewed = nil
        try? await Task.sleep(for: .milliseconds(400))
        let reviewed = model.runToReview(tasks[1])
        await captureSheets(window: window, output: output) {
            model.runBeingReviewed = reviewed
        } dismiss: {
            model.runBeingReviewed = nil
        } name: { "agent-review-\($0)" }
        await captureSheets(window: window, output: output) {
            model.isSettingQueueLimits = true
        } dismiss: {
            model.isSettingQueueLimits = false
        } name: { "agent-queue-limits-\($0)" }
        press("l", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(600))
        let isLimiting = model.isSettingUsageLimits
        if !isLimiting { failures += 1 }
        log("\(isLimiting ? "" : "FAIL ")AGENTS ⇧⌘L opened the weekly limits \(isLimiting)")
        model.isSettingUsageLimits = false
        try? await Task.sleep(for: .milliseconds(400))
        await captureSheets(window: window, output: output) {
            model.isSettingUsageLimits = true
        } dismiss: {
            model.isSettingUsageLimits = false
        } name: { "agent-usage-limits-\($0)" }
        // The brief needs a real folder, so this shows what a missing one looks like.
        await captureSheets(window: window, output: output) {
            model.tasksBeingQueued = [tasks[2], tasks[3]]
        } dismiss: {
            model.tasksBeingQueued = nil
        } name: { "agent-queue-add-\($0)" }
        model.selectedTaskID = nil
        model.agents.stopPretendingRuns()
    }
}
#endif
