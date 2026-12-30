import OpenBoardCore
import SwiftUI

extension AgentQueueState {
    /// One of its agents is at work.
    var isActive: Bool { self == .starting || self == .working || self == .checking }

    var title: String {
        switch self {
        case .waiting: "Waiting"
        case .starting: "Starting"
        case .working: "Working"
        case .checking: "Checking"
        case .review: "Ready for review"
        case .needsYou: "Needs you"
        }
    }

    var symbol: String {
        switch self {
        case .waiting: "clock"
        case .starting: "hourglass"
        case .working, .checking: "sparkles"
        case .review: "checkmark.circle"
        case .needsYou: "exclamationmark.triangle.fill"
        }
    }

    var color: Color {
        switch self {
        case .review: .green
        case .needsYou: .orange
        default: .secondary
        }
    }
}

extension AgentQueue {
    var atWork: Int { items.count { $0.state.isActive } }

    /// "Going, 2 at work", or why it stands still.
    var status: String {
        let working = atWork == 0 ? "" : ", \(atWork) at work"
        if !isGoing { return "Paused\(working)\(paused.isEmpty ? "" : ". \(paused)")" }
        let isWaiting = items.contains { $0.state == .waiting }
        return atWork == 0 && !isWaiting ? "Nothing left to start" : "Going\(working)"
    }
}

extension AgentQueueLimits {
    var text: String {
        let more = switch tries {
        case 0: "no second try when checks fail"
        case 1: "one more try when checks fail"
        default: "\(tries) more tries when checks fail"
        }
        return "Up to \(atOnce) at once, \(minutes) minutes each, \(more)."
    }

    /// The limits as they were typed, or nothing when one isn't a whole number.
    static func typed(atOnce: String, minutes: String, tries: String) -> AgentQueueLimits? {
        let numbers = [atOnce, minutes, tries].compactMap { Int64($0.trimmingCharacters(in: .whitespaces)) }
        return numbers.count == 3 ? AgentQueueLimits(atOnce: numbers[0], minutes: numbers[1], tries: numbers[2]) : nil
    }
}

// MARK: What a person does

extension AppModel {
    /// It isn't in the queue, or it waits there for the person and can be added again.
    func canQueue(_ task: TaskItem?) -> Bool {
        guard let task, canStartAgent(task) else { return false }
        return agents.queued(task.id).map { $0.state == .needsYou } ?? true
    }

    func canQueue(_ module: Module) -> Bool {
        !module.archived && gitHub.projectsWithFolder.contains(module.projectId)
    }

    /// The module's open items, in the order of its board, without those that are there already.
    func queueModule(_ module: Module) {
        guard let ids = attempt({ try agents.hub.queueCandidates(moduleId: module.id) }) else { return }
        let found = ids.compactMap { id in tasks.first { $0.id == id } }
        if found.isEmpty {
            errorMessage = "This module has no work items to start."
        } else {
            tasksBeingQueued = found
        }
    }

    func goOrPauseQueue() {
        let isGoing = agents.queue.isGoing
        changeQueue { try isGoing ? $0.queuePause() : $0.queueGo() }
    }

    /// Something the person just did to the queue.
    func changeQueue(_ work: (AgentHub) throws -> Void) {
        attempt { try work(agents.hub) }
        agents.reloadQueue()
    }

    func stopQueue() {
        Task {
            do { try await agents.stopQueue() } catch { errorMessage = error.userMessage }
            reload()
        }
    }
}

// MARK: Views

private struct StopAllButton: View {
    let model: AppModel

    var body: some View {
        Button(model.agents.isStoppingQueue ? "Stopping…" : "Stop All") { model.stopQueue() }
            .glassButton()
            .disabled(model.agents.isStoppingQueue)
            .fixedSize()
            .help("Ends every agent of the queue and what it started, and pauses the queue. Each keeps its branch.")
    }
}

/// In the sidebar as long as an agent of the queue works, so Stop All is always there. Over the page's
/// corner while the sidebar is hidden.
struct AgentQueueLine: View {
    let model: AppModel
    var isOverPage = false

    var body: some View {
        let count = model.agents.queue.atWork
        if count > 0 {
            let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
            let line = HStack(spacing: 8) {
                Image(systemName: "sparkles")
                Text(count == 1 ? "1 agent at work" : "\(count) agents at work").fontWeight(.semibold)
                if !isOverPage { Spacer(minLength: 4) }
                StopAllButton(model: model)
            }
            .controlSize(.small)
            .padding(10)
            if isOverPage {
                line.liquidGlass(in: shape)
                    .shadow(color: .black.opacity(0.18), radius: 14, y: 5)
                    .padding(20)
            } else {
                line.background(.primary.opacity(0.07), in: shape)
                    .padding(.horizontal, 12)
                    .padding(.top, 6)
            }
        }
    }
}

/// The queue on the Agents page. While it's empty, how to fill it.
struct AgentQueueCard: View {
    let model: AppModel
    let tasks: [String: TaskItem]

    var body: some View {
        let queue = model.agents.queue
        Card(title: "Queue", symbol: "list.number") {
            if queue.items.isEmpty {
                Text("Line up work items, and agents work through them while you do something else. Choose Add to Queue on a work item or a module.")
                    .foregroundStyle(.secondary)
            } else {
                top(queue)
                if !queue.isGoing {
                    Text(verbatim: agentQueueNotice()).font(.caption).foregroundStyle(.secondary)
                }
                VStack(spacing: 0) {
                    ForEach(Array(queue.items.enumerated()), id: \.element.taskId) { index, item in
                        // Items that were archived, or whose project was, have no place to open.
                        if let task = tasks[item.taskId] {
                            Divider()
                            AgentQueueRow(model: model, item: item, task: task, index: index, last: queue.items.count - 1)
                        }
                    }
                }
            }
        }
    }

    private func top(_ queue: AgentQueue) -> some View {
        HStack(spacing: 6) {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: queue.status).font(.callout.weight(.semibold))
                Text(verbatim: queue.limits.text).font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            Button(queue.isGoing ? "Pause" : "Go") { model.goOrPauseQueue() }
                .glassButton(prominent: !queue.isGoing)
                .help(queue.isGoing ? "Starts nothing new. Agents at work go on. (⌥⇧⌘J)"
                    : "Starts agents in this order, each in your terminal (⌥⇧⌘J)")
            if queue.atWork > 0 { StopAllButton(model: model) }
            Button { model.isSettingQueueLimits = true } label: { Image(systemName: "slider.horizontal.3") }
                .glassButton(circle: true)
                .help("Limits…")
                .accessibilityLabel("Limits of the queue")
        }
        .controlSize(.small)
    }
}

private struct AgentQueueRow: View {
    let model: AppModel
    let item: AgentQueueItem
    let task: TaskItem
    let index: Int
    let last: Int

    var body: some View {
        HStack(spacing: 12) {
            Text("\(index + 1)").font(.caption).monospacedDigit().foregroundStyle(.secondary).frame(width: 18)
            Button {
                model.open(task)
                model.agents.isAskedForRuns = true
            } label: {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text(model.identifier(of: task)).font(.caption.monospaced()).foregroundStyle(.secondary)
                        Text(verbatim: task.title).font(.callout.weight(.semibold)).lineLimit(1)
                    }
                    Text(verbatim: about).font(.caption).foregroundStyle(.secondary)
                    if !item.warning.isEmpty {
                        Text(verbatim: item.warning).font(.caption).foregroundStyle(.orange)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Label {
                Text(item.state.title)
            } icon: {
                Image(systemName: item.state.symbol).foregroundStyle(item.state.color)
            }
            .font(.caption.weight(.medium))
            .fixedSize()
            if !item.state.isActive, let run = model.runToReview(task) {
                Button("Review…") { model.runBeingReviewed = run }.glassButton().controlSize(.small)
            }
            // One at work, alone in the queue, has no other place to go.
            if last > 0 || !item.state.isActive {
                Menu { places } label: { Image(systemName: "ellipsis") }
                    .glassMenu(circle: true)
                    .controlSize(.small)
                    .help("Place in the queue")
                    .accessibilityLabel("Place of \(model.identifier(of: task)) in the queue")
            }
        }
        .padding(.vertical, 10)
    }

    private var about: String {
        let agent = model.agents.name(of: item.agent) ?? item.agent
        return item.why.isEmpty ? agent : "\(agent) · \(item.why)"
    }

    @ViewBuilder
    private var places: some View {
        if item.state == .needsYou, model.canQueue(task) {
            Button("Add Again…") { model.tasksBeingQueued = [task] }
        }
        if index > 0 { Button("Move Up") { move(to: index - 1) } }
        if index < last { Button("Move Down") { move(to: index + 1) } }
        if index > 1 { Button("Move to Top") { move(to: 0) } }
        if !item.state.isActive {
            Button("Remove from Queue") { model.changeQueue { try $0.queueRemove(taskId: task.id) } }
        }
    }

    private func move(to place: Int) {
        model.changeQueue { try $0.queueMove(taskId: task.id, index: UInt32(place)) }
    }
}

/// Shows what the agent will read of each item, and adds them all. They are of one project.
struct QueueTasksSheet: View {
    let model: AppModel
    let tasks: [TaskItem]
    @ViewState private var choice = Choice()
    /// The choice the brief below was written for, and the brief.
    @ViewState private var written: (choice: Choice, brief: String)?
    @ViewState private var problem: String?
    @Environment(\.dismiss) private var dismiss

    private struct Choice: Equatable {
        var agent = ""
        var taskID = ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(title).font(.headline)
            Picker("Agent", selection: $choice.agent) {
                ForEach(model.agents.profiles, id: \.id) { Text($0.name).tag($0.id) }
            }
            if tasks.count > 1 {
                Picker("Item", selection: $choice.taskID) {
                    ForEach(tasks, id: \.id) { Text(verbatim: "\(model.identifier(of: $0)): \($0.title)").tag($0.id) }
                }
            }
            Text("What the agent will read").font(.subheadline.weight(.semibold))
            ScrollView {
                Text(verbatim: written?.brief ?? "")
                    .font(.callout)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            // Another item starts at its top.
            .id(choice.taskID)
            .frame(height: 260)
            .background(Color(nsColor: .textBackgroundColor), in: .rect(cornerRadius: 8))
            .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
            Group {
                Text("Read it now: other people may have written parts of it, and you won’t be asked again. An item whose text changes after this waits until you add it again.")
                Text(verbatim: agentQueueNotice())
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            if let problem {
                Label {
                    Text(verbatim: problem).fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                }
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Add to Queue", action: add)
                    .keyboardShortcut(.defaultAction)
                    .disabled(written == nil || written?.choice != choice)
            }
        }
        .padding(20)
        .frame(width: 560)
        .onAppear(perform: suggest)
        .task(id: choice) { await write() }
    }

    private var title: String {
        guard tasks.count == 1, let task = tasks.first else { return "Add \(tasks.count) Work Items to the Queue" }
        return "Add \(model.identifier(of: task)) to the Queue"
    }

    private func suggest() {
        guard let first = tasks.first else { return }
        model.agents.reload()
        let suggested = (try? model.agents.hub.suggestedAgent(projectId: first.projectId)) ?? nil
        choice = Choice(agent: suggested ?? model.agents.profiles.first?.id ?? "", taskID: first.id)
    }

    /// It asks Git about the branch, so not on the main thread.
    private func write() async {
        let wanted = choice
        guard !wanted.agent.isEmpty else { return }
        let hub = model.agents.hub
        do {
            let branch = try model.gitHub.hub.suggestedBranch(taskId: wanted.taskID)
            let brief = try await offMain { try hub.brief(taskId: wanted.taskID, agent: wanted.agent, branch: branch) }
            guard !Task.isCancelled else { return }
            written = (wanted, brief)
            problem = nil
        } catch {
            guard !Task.isCancelled else { return }
            written = nil
            problem = error.userMessage
        }
    }

    private func add() {
        do {
            try model.agents.hub.queueAdd(taskIds: tasks.map(\.id), agent: choice.agent)
        } catch {
            problem = error.userMessage
            return
        }
        model.agents.reloadQueue()
        dismiss()
        model.destination = .agents
    }
}

/// The fields hold text: one bound to a number only has it once typing ended, which Return on Save doesn't do.
struct QueueLimitsSheet: View {
    let model: AppModel
    @ViewState private var atOnce = "2"
    @ViewState private var minutes = "45"
    @ViewState private var tries = "1"
    @ViewState private var problem: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Limits of the Queue").font(.headline)
            number("Agents at once", $atOnce, 1...8)
            number("Minutes for each", $minutes, 5...720, step: 5)
            number("More tries when the checks fail", $tries, 0...5)
            Text("An agent that takes longer is stopped, one that waits for your answer too. Its item then says that it needs you, and the next one starts.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let problem { Text(verbatim: problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Save", action: save)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 400)
        .onAppear {
            let now = model.agents.queue.limits
            (atOnce, minutes, tries) = (String(now.atOnce), String(now.minutes), String(now.tries))
        }
    }

    private func number(_ title: String, _ text: Binding<String>, _ range: ClosedRange<Int>, step: Int = 1) -> some View {
        let value = Binding(
            get: { Int(text.wrappedValue.trimmingCharacters(in: .whitespaces)) ?? range.lowerBound },
            set: { text.wrappedValue = String($0) }
        )
        return LabeledContent(title) {
            HStack(spacing: 4) {
                TextField(title, text: text)
                    .labelsHidden()
                    .textFieldStyle(.roundedBorder)
                    .multilineTextAlignment(.trailing)
                    .frame(width: 60)
                Stepper(title, value: value, in: range, step: step).labelsHidden()
            }
        }
    }

    /// A number that was typed out of range is refused by the core, in words.
    private func save() {
        guard let limits = AgentQueueLimits.typed(atOnce: atOnce, minutes: minutes, tries: tries) else {
            problem = "Type a whole number in each field."
            return
        }
        do {
            try model.agents.hub.setQueueLimits(limits: limits)
        } catch {
            problem = error.userMessage
            return
        }
        model.agents.reloadQueue()
        dismiss()
    }
}

struct QueuePrompts: ViewModifier {
    @Bindable var model: AppModel

    private struct Queued: Identifiable {
        let tasks: [TaskItem]
        var id: String { tasks.map(\.id).joined(separator: " ") }
    }

    func body(content: Content) -> some View {
        content
            .sheet(item: Binding(
                get: { model.tasksBeingQueued.map(Queued.init) },
                set: { model.tasksBeingQueued = $0?.tasks }
            )) { shown in
                QueueTasksSheet(model: model, tasks: shown.tasks)
            }
            .sheet(isPresented: $model.isSettingQueueLimits) {
                QueueLimitsSheet(model: model)
            }
            .sheet(isPresented: $model.isSettingUsageLimits) {
                UsageLimitsSheet(model: model)
            }
    }
}
