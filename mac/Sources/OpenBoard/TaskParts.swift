import OpenBoardCore
import SwiftUI

enum Board {
    static let laneWidth: CGFloat = 300
    static let minLaneWidth: CGFloat = 240
    static let laneSpacing: CGFloat = 12
    static let foldedLaneWidth: CGFloat = 40
    static let cardCorner: CGFloat = 8
    static let laneCorner: CGFloat = 12
    nonisolated static let space = "board"
    /// One curve for every board movement, so hover, drop, and reflow feel like one motion.
    static let motion = Animation.spring(duration: 0.28, bounce: 0.12)
}

struct StatusIcon: View {
    let status: TaskStatus

    var body: some View {
        Image(systemName: status.symbol)
            .foregroundStyle(status.color)
            .fontWeight(.semibold)
            .accessibilityLabel(status.title)
    }
}

struct DueChip: View {
    let dueDate: String
    let isDone: Bool

    private var isOverdue: Bool {
        !isDone && Day.isOverdue(dueDate)
    }

    var body: some View {
        Chip {
            Image(systemName: "calendar")
            Text(Day.label(for: dueDate))
        }
        .foregroundStyle(isOverdue ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
    }
}

struct BlockedChip: View {
    var body: some View {
        Chip {
            Image(systemName: "exclamationmark.octagon.fill")
                .foregroundStyle(.red)
            Text("Blocked")
                .foregroundStyle(.red)
        }
        .help("Blocked by an unfinished work item")
        .accessibilityLabel("Blocked by an unfinished work item")
    }
}

/// A board card: id, title, then a row of property chips. Which properties show is a display setting.
struct TaskCard: View {
    let task: TaskItem
    let identifier: String
    let labels: [TaskLabel]
    var module: Module?
    let isSelected: Bool
    var isBlocked = false
    var subtasks: SubtaskCount?
    var parent: TaskItem?
    /// The subtasks listed on the card; `nil` while they're folded away.
    var parts: [TaskItem]?
    var onUnfold: (() -> Void)?
    var onOpenPart: ((TaskItem) -> Void)?
    var gitHub: GitHubTask?
    var agentRun: AgentRun?
    var assignee: Member?
    /// What others changed on it since the person here last looked.
    var news: String?
    /// In-place rename: the card shows a text field while `isRenaming`; a click on the title calls
    /// `onTitleClick`, and the field reports the new title (or `nil` for Escape) to `onRename`.
    var isRenaming = false
    var onTitleClick: (() -> Void)?
    var onRename: ((String?) -> Void)?
    @AppStorage(SettingKey.density) private var density: CardDensity = .comfortable
    @AppStorage(SettingKey.showTaskID) private var showsID = true
    @AppStorage(SettingKey.showPriority) private var showsPriority = true
    @AppStorage(SettingKey.showDueDate) private var showsDueDate = true
    @AppStorage(SettingKey.showLabels) private var showsLabels = true
    @AppStorage(SettingKey.showModule) private var showsModule = true
    @AppStorage(SettingKey.showAssignee) private var showsAssignee = true
    @AppStorage(SettingKey.cardStyle) private var style: SurfaceStyle = .glass
    @ViewState private var isHovered = false

    private var compositesGlassContent: Bool {
        #if TEST_TOOLS
        CardRasterExperiment.glassEnabled
        #else
        true
        #endif
    }

    private var isDone: Bool {
        task.status == .done
    }

    private var priorityShown: Bool {
        showsPriority && task.priority != .noPriority
    }

    private var hasProperties: Bool {
        isBlocked
            || subtasks != nil
            || priorityShown
            || task.repeatRule != nil
            || (showsDueDate && task.dueDate != nil)
            || (showsLabels && !labels.isEmpty)
            || (showsModule && module != nil)
            || task.agentSession.holds
            || agentRun != nil
            || gitHub?.chip != nil
    }

    var body: some View {
        #if TEST_TOOLS
        let _ = { if DragProfile.active { DragProfile.taskBodies += 1 } }()
        #endif
        VStack(alignment: .leading, spacing: density.spacing) {
            let person = showsAssignee ? assignee : nil
            if showsID || person != nil || news != nil {
                HStack(spacing: 6) {
                    if showsID {
                        KindIcon(kind: task.kind)
                        Text(identifier)
                            .font(.system(size: 11, weight: .medium).monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    if let news { NewsDot(told: news) }
                    if let person {
                        Spacer(minLength: 0)
                        AssigneePicture(member: person)
                    }
                }
            }
            if let parent {
                Text(parent.title)
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .help("Part of \(parent.title)")
                    .accessibilityLabel("Part of \(parent.title)")
            }
            if isRenaming, let onRename {
                TitleField(title: task.title, font: .system(size: 13, weight: .medium), commit: onRename)
            } else {
                Text(task.title)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(isDone ? .secondary : .primary)
                    .lineLimit(3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                    .onTapGesture { onTitleClick?() }
                    .allowsHitTesting(onTitleClick != nil)
            }
            if hasProperties {
                FlowLayout(spacing: 4) {
                    if isBlocked {
                        BlockedChip()
                    }
                    if let subtasks {
                        SubtaskChip(count: subtasks, isUnfolded: parts != nil, onUnfold: onUnfold)
                    }
                    if priorityShown {
                        Chip { PriorityIcon(priority: task.priority) }
                    }
                    if showsLabels {
                        if labels.count > 2 {
                            Chip {
                                Circle().fill(Palette.color(labels[0].color)).frame(width: 7, height: 7)
                                Text("\(labels.count) labels").foregroundStyle(.secondary)
                            }
                            .help(labels.map(\.name).joined(separator: ", "))
                        } else {
                            ForEach(labels, id: \.id) { LabelChip(label: $0) }
                        }
                    }
                    if showsModule, let module {
                        Chip {
                            Image(systemName: "shippingbox").foregroundStyle(.secondary)
                            Text(module.name).lineLimit(1).foregroundStyle(.secondary)
                        }
                        .help("Module: \(module.name)")
                    }
                    if let rule = task.repeatRule {
                        Image(systemName: "repeat").help("Repeat · \(rule)")
                    }
                    if showsDueDate, let dueDate = task.dueDate {
                        DueChip(dueDate: dueDate, isDone: isDone)
                    }
                    if let gitHub {
                        GitHubChip(item: gitHub)
                        if showsAssignee { GitHubPeopleChip(item: gitHub, showsMe: assignee?.isMe == true) }
                    }
                    if let agentRun {
                        AgentRunChip(run: agentRun)
                    } else if task.agentSession.holds {
                        AgentChip(task: task)
                    }
                }
            }
            if let parts {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(parts, id: \.id) { part in
                        CardPart(part: part) { onOpenPart?(part) }
                    }
                }
            }
            if let agentRun, !agentRun.gist.isEmpty {
                Text(verbatim: agentRun.gist)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(density.padding)
        .modifier(CardContentCompositing(isEditing: isRenaming || style != .glass || !compositesGlassContent))
        .modifier(CardSurface(style: style, isSelected: isSelected, isHovered: isHovered))
        .modifier(CardContentCompositing(isEditing: isRenaming || style == .glass))
        .contentShape(RoundedRectangle(cornerRadius: Board.cardCorner, style: .continuous))
        .onHover { isHovered = $0 }
        .animation(.easeOut(duration: 0.12), value: isHovered)
    }
}

/// Flatten the solid card, or only the contents of a glass card, while its row moves.
/// Native glass and editors stay outside drawingGroup, which cannot render AppKit-backed views.
private struct CardContentCompositing: ViewModifier {
    let isEditing: Bool
    private var enabled: Bool {
        #if TEST_TOOLS
        CardRasterExperiment.enabled
        #else
        true
        #endif
    }
    func body(content: Content) -> some View {
        if enabled && !isEditing { content.drawingGroup() }
        else { content }
    }
}

/// Context menu for a task, shared by the board and the backlog.
struct TaskMenu: View {
    let model: AppModel
    let task: TaskItem

    var body: some View {
        let lanes = model.lanes(forProject: task.projectId)
        let labels = model.labels(forProject: task.projectId)
        Button("Rename") { model.beginRename(task) }
        PinMenuItem(model: model, kind: .task, itemID: task.id, projectID: task.projectId)
        Divider()
        Picker("Status", selection: Binding(
            get: { task.laneId },
            set: { laneID in
                if let lane = lanes.first(where: { $0.id == laneID }) { model.moveTask(task.id, to: lane, at: 0) }
            }
        )) {
            ForEach(lanes, id: \.id) { lane in
                Label(lane.name, systemImage: lane.status.symbol).tag(lane.id)
            }
        }
        Picker("Priority", selection: Binding(get: { task.priority }, set: { model.setPriority($0, of: task) })) {
            ForEach(Priority.all, id: \.self) { Text($0.title).tag($0) }
        }
        Picker("Type", selection: Binding(get: { task.kind }, set: { kind in
            var edited = task
            edited.kind = kind
            model.save(edited, from: task)
        })) {
            ForEach(TaskKind.all, id: \.self) { Label($0.title, systemImage: $0.symbol).tag($0) }
        }
        AssignMenu(model: model, task: task)
        if !labels.isEmpty {
            Menu("Labels") {
                ForEach(labels, id: \.id) { label in
                    Toggle(label.name, isOn: Binding(
                        get: { task.labelIds.contains(label.id) },
                        set: { _ in model.toggle(label, on: task) }
                    ))
                }
            }
        }
        Divider()
        Button("Copy ID") {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(model.identifier(of: task), forType: .string)
        }
        Button("Add Link…") {
            model.taskAddingLink = task
        }
        Button("Add Subtask…") { model.beginSubtask(of: task) }
        if model.subtaskCounts[task.id] != nil {
            Button(model.unfoldedTaskIDs.contains(task.id) ? "Fold Subtasks on Card" : "Show Subtasks on Card") { model.toggleUnfolded(task) }
        }
        Button(task.parentId == nil ? "Set Parent…" : "Change Parent…") { model.chooseParent(of: task) }
        if model.canStartWork(task) {
            Button("Start Work…") { model.taskStartingWork = task }
        }
        if let run = model.runToReview(task) {
            Button("Review Agent’s Work…") { model.runBeingReviewed = run }
        }
        if model.canStartAgent(task) {
            Button("Start with Agent…") { model.taskStartingAgent = task }
        }
        if model.canQueue(task) {
            Button("Add to Agents’ Queue…") { model.tasksBeingQueued = [task] }
        }
        if model.canCreateGitHubIssue(task) {
            Button("Create GitHub Issue…") { model.taskBecomingIssue = task }
        }
        Divider()
        if task.agentSession.holds {
            Button("Release from \(task.agent)") { model.releaseTask(task) }
        }
        Button("Archive") { model.archiveTask(task) }
        Button("Delete Task…", role: .destructive) { model.requestDelete(task) }
    }
}

/// A wrapping field that adds tasks to `lane` on Return and closes on Escape or when emptied and left.
struct NewTaskField: View {
    let model: AppModel
    let lane: Lane
    var cardStyle = true
    /// How often the field has shown: each time it takes the keyboard (`PlainTextField.focusRequest`).
    @ViewState private var showings = 0

    /// Kept in the model, so folding the lane doesn't lose it.
    private var title: Binding<String> {
        Binding { model.newTaskTitle(in: lane) } set: { model.setNewTaskTitle($0, in: lane) }
    }

    var body: some View {
        PlainTextField(
            placeholder: "Task title", text: title,
            font: .systemFont(ofSize: 13, weight: .medium),
            wraps: true, focusesOnAppear: true, placesCaretAtEnd: true, focusRequest: showings,
            onSubmit: {
                if model.addTask(titled: title.wrappedValue, in: lane) { title.wrappedValue = "" }
            },
            onCancel: close,
            onEndEditing: { if title.wrappedValue.isEmpty { close() } }
        )
            .padding(cardStyle ? 12 : 0)
            .background {
                if cardStyle {
                    RoundedRectangle(cornerRadius: Board.cardCorner, style: .continuous)
                        .fill(Color(nsColor: .controlBackgroundColor))
                }
            }
            .overlay {
                if cardStyle {
                    RoundedRectangle(cornerRadius: Board.cardCorner, style: .continuous)
                        .strokeBorder(.tint, lineWidth: 1.5)
                }
            }
            .onAppear { showings += 1 }
    }

    private func close() {
        title.wrappedValue = ""
        if model.addingTaskInLaneID == lane.id { model.addingTaskInLaneID = nil }
    }
}

/// A board card's background: solid with a hairline, or Liquid Glass (Settings > Board > Cards).
private struct CardSurface: ViewModifier {
    let style: SurfaceStyle
    let isSelected: Bool
    let isHovered: Bool

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: Board.cardCorner, style: .continuous)
        switch style {
        case .solid:
            content
                .background(
                    shape
                        .fill(Color(nsColor: .controlBackgroundColor))
                        .shadow(color: .black.opacity(isHovered ? 0.10 : 0.04), radius: isHovered ? 4 : 1, y: 1)
                )
                .overlay(
                    shape.strokeBorder(
                        isSelected ? AnyShapeStyle(.tint) : AnyShapeStyle(.separator.opacity(isHovered ? 1 : 0.7)),
                        lineWidth: isSelected ? 1.5 : 1
                    )
                )
        case .glass:
            content
                .liquidGlass(in: shape, interactive: true, style: .glass)
                .overlay {
                    if isSelected { shape.strokeBorder(.tint, lineWidth: 1.5) }
                }
        }
    }
}

/// A task title edited in place. Return saves, Escape cancels, clicking elsewhere saves.
struct TitleField: View {
    let title: String
    let font: Font
    let commit: (String?) -> Void
    @ViewState private var text = ""
    @ViewState private var isDone = false
    @FocusState private var isFocused: Bool

    var body: some View {
        TextField("Title", text: $text, axis: .vertical)
            .textFieldStyle(.plain)
            .font(font)
            .lineLimit(1...4)
            .focused($isFocused)
            .onSubmit { finish(text) }
            .onExitCommand { finish(nil) }
            .onChange(of: isFocused) { if !isFocused { finish(text) } }
            .task {
                text = title
                try? await Task.sleep(for: .milliseconds(40))
                isFocused = true
            }
    }

    private func finish(_ value: String?) {
        guard !isDone else { return }
        isDone = true
        commit(value)
    }
}

struct RepeatMenu: View {
    @Binding var rule: String?

    var body: some View {
        Menu {
            ForEach(repeatChoices(current: rule), id: \.title) { choice in
                Button(choice.title) { rule = choice.rule }
            }
        } label: {
            Label(rule ?? "Repeat", systemImage: "repeat").lineLimit(1)
        }
        .glassMenu()
    }
}
