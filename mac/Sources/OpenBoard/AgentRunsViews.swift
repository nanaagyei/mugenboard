import AppKit
import OpenBoardCore
import SwiftUI

extension AgentRunState {
    var title: String {
        switch self {
        case .starting: "Starting"
        case .working: "Working"
        case .waiting: "Waiting for you"
        case .review: "Ready for review"
        case .done: "Done"
        case .stopped: "Stopped"
        case .failed: "Didn’t start"
        case .lost: "Ended unexpectedly"
        }
    }

    var symbol: String {
        switch self {
        case .starting: "hourglass"
        case .working: "sparkles"
        case .waiting: "hand.raised.fill"
        case .review: "checkmark.circle"
        case .done: "checkmark.circle.fill"
        case .stopped: "stop.circle"
        case .failed, .lost: "exclamationmark.triangle.fill"
        }
    }

    var color: Color {
        switch self {
        case .waiting, .failed, .lost: .orange
        case .review: .green
        default: .secondary
        }
    }
}

extension AgentRun {
    /// What it said last: its summary once it ended, its note until then.
    var words: String { summary.isEmpty ? note : summary }
    /// The first line of that, for a card or a list. The rest, with its code and diagrams, is in the review.
    var gist: String { noteGist(notes: words) }

    var start: Date { Date(timeIntervalSince1970: Double(startedAt) / 1000) }

    var hasFolder: Bool {
        var isFolder: ObjCBool = false
        return FileManager.default.fileExists(atPath: folder, isDirectory: &isFolder) && isFolder.boolValue
    }

    /// How long it has run at `now`, or ran until it ended, when that is known.
    func length(now: Date) -> String? {
        if isRunning { return Self.span(now.timeIntervalSince(start)) }
        return endedAt.map { Self.span(Double($0 - startedAt) / 1000) }
    }

    /// "12 min", "3 h", "2 d".
    static func span(_ seconds: TimeInterval) -> String {
        let minutes = Int(max(0, seconds) / 60)
        switch minutes {
        case 0: return "under a minute"
        case 1..<60: return "\(minutes) min"
        case 60..<1440: return "\(minutes / 60) h"
        default: return "\(minutes / 1440) d"
        }
    }
}

/// The agent on a card: how long it has worked, or what it waits for.
struct AgentRunChip: View {
    let run: AgentRun

    var body: some View {
        TimelineView(.everyMinute) { _ in
            Chip {
                Image(systemName: run.state.symbol).foregroundStyle(run.state.color)
                Text("\(run.agent) · \(status)").lineLimit(1).foregroundStyle(.secondary)
            }
        }
        .help("\(run.state.title), started \(run.start.formatted(date: .abbreviated, time: .shortened))")
        .accessibilityLabel("Agent \(run.agent), \(run.state.title)")
    }

    private var status: String {
        switch run.state {
        case .working: AgentRun.span(Date.now.timeIntervalSince(run.start))
        case .review: run.checks.title.map { "\(run.state.title) · \($0.lowercased())" } ?? run.state.title
        default: run.state.title
        }
    }
}

private struct AgentRunStatus: View {
    let run: AgentRun

    var body: some View {
        HStack(spacing: 8) {
            if let checks = run.checks.title { Text(checks).foregroundStyle(run.checks.color) }
            Label {
                Text(run.state.title)
            } icon: {
                Image(systemName: run.state.symbol).foregroundStyle(run.state.color)
            }
        }
        .font(.caption.weight(.medium))
        .fixedSize()
    }
}

/// Review, Resume, Stop, and its folder.
private struct AgentRunActions: View {
    let model: AppModel
    let run: AgentRun

    var body: some View {
        HStack(spacing: 6) {
            if run.state == .review {
                Button("Review…") { model.runBeingReviewed = run }
                    .glassButton(prominent: true)
                    .help("Look at what it changed, then accept it, ask for changes, or discard it")
            } else if run.canResume {
                Button("Resume") { model.resumeAgent(run) }
                    .glassButton(prominent: run.state == .lost)
                    .disabled(model.agents.resuming.contains(run.id))
                    .help("Open your terminal, where the agent goes on with the same session")
            }
            if run.isRunning {
                Button("Stop…") { model.runBeingStopped = run }
                    .glassButton()
            }
            if run.hasFolder {
                Button {
                    NSWorkspace.shared.open(URL(filePath: run.folder, directoryHint: .isDirectory))
                } label: {
                    Image(systemName: "folder")
                }
                .glassButton(circle: true)
                .help("Open its folder, \(run.folder)")
                .accessibilityLabel("Open its folder")
            }
        }
        .controlSize(.small)
    }
}

/// The task panel's Runs tab: every start of an agent on the item, newest first.
struct TaskRunsView: View {
    let model: AppModel
    let task: TaskItem

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 8) {
                ForEach(model.agents.runs(on: task.id), id: \.id) { run in
                    GlassGroup { AgentRunCard(model: model, run: run) }
                }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 12)
        }
        .scrollIndicators(.never)
    }
}

private struct AgentRunCard: View {
    let model: AppModel
    let run: AgentRun
    @ViewState private var files: [AgentRunFile]?
    @ViewState private var problem: String?
    @ViewState private var showsFiles = false

    /// Longer lists end with how many more there are; the folder has them all.
    private static let maxFiles = 40

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(model.agents.name(of: run.agent) ?? run.agent).font(.callout.weight(.semibold))
                Spacer()
                AgentRunStatus(run: run)
            }
            Text(when).font(.caption).foregroundStyle(.secondary)
            if !run.usage.isEmpty { Text(verbatim: run.usage).font(.caption).foregroundStyle(.secondary) }
            Text(verbatim: run.branch)
                .font(.caption.monospaced())
                .lineLimit(1)
                .truncationMode(.middle)
                .help(run.branch)
            if !run.words.isEmpty {
                MarkdownEditor(text: .constant(run.words), isEditable: false, imagePath: model.noteImagePath)
            }
            changes
            AgentRunActions(model: model, run: run)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(12)
        .task(id: run) { await look() }
    }

    private var when: String {
        let started = "Started \(run.start.formatted(date: .abbreviated, time: .shortened))"
        guard !run.isRunning, let length = run.length(now: .now) else { return started }
        return "\(started), ran \(length)"
    }

    @ViewBuilder
    private var changes: some View {
        if let problem {
            Text(problem).font(.caption).foregroundStyle(.secondary)
        } else if let files, files.isEmpty {
            Text("No files changed").font(.caption).foregroundStyle(.secondary)
        } else if let files {
            DisclosureGroup(files.count == 1 ? "1 file changed" : "\(files.count) files changed", isExpanded: $showsFiles) {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(files.prefix(Self.maxFiles), id: \.path) { file in
                        HStack {
                            Text(verbatim: file.path).lineLimit(1).truncationMode(.head).help(file.path)
                            Spacer()
                            Text(file.change.title).foregroundStyle(.secondary)
                        }
                    }
                    if files.count > Self.maxFiles {
                        Text("and \(files.count - Self.maxFiles) more").foregroundStyle(.secondary)
                    }
                }
                .font(.caption)
                .padding(.top, 4)
            }
            .font(.caption)
        }
    }

    /// Asks Git, so not on the main thread.
    private func look() async {
        guard run.hasFolder else { return }
        do {
            let found = try await model.agents.files(of: run)
            guard !Task.isCancelled else { return }
            (files, problem) = (found, nil)
        } catch {
            guard !Task.isCancelled else { return }
            (files, problem) = (nil, error.userMessage)
        }
    }
}

extension AgentFileChange {
    var title: String {
        switch self {
        case .added: "Added"
        case .changed: "Changed"
        case .deleted: "Deleted"
        }
    }
}

/// Every agent started on this Mac, in every project, with those that wait for the person on top.
struct AgentsPage: View {
    let model: AppModel

    private struct Row: Identifiable {
        let run: AgentRun
        let task: TaskItem
        var id: String { run.id }
    }

    var body: some View {
        // Items that were archived, or whose project was, have no place to open.
        let tasks = Dictionary(model.tasks.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let rows = model.agents.runs.compactMap { run in tasks[run.taskId].map { Row(run: run, task: $0) } }
        if rows.isEmpty, model.agents.queue.items.isEmpty, model.agents.usage?.isEmpty != false {
            ContentUnavailableView(
                "No Agents Yet", systemImage: "sparkles",
                description: Text("Choose Start with Agent on a work item, or Add to Queue to line up several. Every start shows here, on this Mac only."))
        } else {
            let atWork = { (run: AgentRun) in run.isRunning || run.state == .starting }
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Agents").font(.largeTitle.weight(.semibold))
                        Text("Agents you started on this Mac. Nobody else sees this list.").foregroundStyle(.secondary)
                    }
                    AgentQueueCard(model: model, tasks: tasks)
                    if let usage = model.agents.usage { UsageCard(model: model, usage: usage) }
                    section("Waiting for You", "hand.raised", rows.filter { $0.run.needsYou })
                    section("At Work", "sparkles", rows.filter { !$0.run.needsYou && atWork($0.run) })
                    section("Earlier", "clock", rows.filter { !$0.run.needsYou && !atWork($0.run) })
                }
                .padding(28)
                .frame(maxWidth: 1100, alignment: .leading)
            }
        }
    }

    @ViewBuilder
    private func section(_ title: String, _ symbol: String, _ rows: [Row]) -> some View {
        if !rows.isEmpty {
            Card(title: title, symbol: symbol) {
                LazyVStack(spacing: 0) {
                    ForEach(rows) { row in
                        AgentRunRow(model: model, run: row.run, task: row.task)
                        if row.id != rows.last?.id { Divider() }
                    }
                }
            }
        }
    }
}

private struct AgentRunRow: View {
    let model: AppModel
    let run: AgentRun
    let task: TaskItem

    var body: some View {
        HStack(spacing: 12) {
            Button {
                model.open(task)
                model.agents.isAskedForRuns = true
            } label: {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text(model.identifier(of: task)).font(.caption.monospaced()).foregroundStyle(.secondary)
                        Text(task.title).font(.callout.weight(.semibold)).lineLimit(1)
                    }
                    if !run.gist.isEmpty {
                        Text(verbatim: run.gist).font(.callout).lineLimit(3)
                    }
                    TimelineView(.everyMinute) { _ in
                        Text(when).font(.caption).foregroundStyle(.secondary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Show its runs")
            AgentRunStatus(run: run)
            AgentRunActions(model: model, run: run)
        }
        .padding(.vertical, 10)
    }

    private var when: String {
        let agent = model.agents.name(of: run.agent) ?? run.agent
        let length = run.length(now: .now)
        if run.isRunning, let length { return "\(agent) · at it for \(length)" }
        let started = "\(agent) · \(run.start.formatted(date: .abbreviated, time: .shortened))"
        return length.map { "\(started) · ran \($0)" } ?? started
    }
}

/// Opens the Agents page (⇧⌘J), with how many wait for the person. Shown once an agent was started or
/// an item lined up.
struct AgentsButton: View {
    let model: AppModel

    var body: some View {
        let waiting = model.agents.runs.count { $0.needsYou }
        let isSelected = model.destination == .agents
        if !model.agents.runs.isEmpty || !model.agents.queue.items.isEmpty || isSelected {
            Button {
                model.destination = .agents
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "sparkles")
                    if waiting > 0 { Text("\(waiting)").font(.caption.weight(.semibold)).monospacedDigit() }
                }
            }
            .glassButton(circle: waiting == 0)
            .controlSize(.small)
            .focusEffectDisabled()
            .focusable(false)
            .help(waiting > 0 ? "Agents: \(waiting) waiting for you (⇧⌘J)" : "Agents (⇧⌘J)")
            .accessibilityLabel(waiting > 0 ? "Agents, \(waiting) waiting for you" : "Agents")
            .accessibilityAddTraits(isSelected ? .isSelected : [])
        }
    }
}
