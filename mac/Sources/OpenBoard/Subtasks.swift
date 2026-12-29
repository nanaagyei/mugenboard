import OpenBoardCore
import SwiftUI

/// How many subtasks an item has, and how many of them are done.
struct SubtaskCount: Equatable {
    var done = 0
    var total = 0

    /// By parent, for the loaded items. Archived ones aren't loaded, so they don't count.
    static func byParent(_ tasks: [TaskItem]) -> [String: SubtaskCount] {
        var counts: [String: SubtaskCount] = [:]
        for task in tasks {
            guard let parentID = task.parentId else { continue }
            counts[parentID, default: SubtaskCount()].total += 1
            if task.status == .done { counts[parentID, default: SubtaskCount()].done += 1 }
        }
        return counts
    }
}

extension AppModel {
    func subtasks(of task: TaskItem) -> [TaskItem] {
        tasks(forProject: task.projectId).filter { $0.parentId == task.id }
    }

    /// The parent, archived ones too.
    func parent(of task: TaskItem) -> TaskItem? {
        task.parentId.flatMap { findTask(byID: $0) }
    }

    /// The item and everything below it: none of these can be its parent.
    func family(of task: TaskItem) -> Set<String> {
        let children = Dictionary(grouping: tasks(forProject: task.projectId).filter { $0.parentId != nil }) { $0.parentId ?? "" }
        var found: Set<String> = [task.id]
        var next = [task.id]
        while let id = next.popLast() {
            for child in children[id] ?? [] where found.insert(child.id).inserted { next.append(child.id) }
        }
        return found
    }

    /// Adds an item to the To Do lane, as a part of `parent`.
    @discardableResult
    func addSubtask(to parent: TaskItem, title: String) -> Bool {
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let lanes = self.lanes(forProject: parent.projectId)
        guard !title.isEmpty, let lane = lanes.first(where: { $0.status == .todo }) ?? lanes.first else { return false }
        guard attempt({
            try store.createTaskWithParent(laneId: lane.id, title: title, atTop: false, parentId: parent.id)
        }) != nil else { return false }
        reloadTasks()
        return true
    }

    @discardableResult
    func setParent(of task: TaskItem, to parentID: String?) -> Bool {
        var edited = task
        edited.parentId = parentID
        guard attempt({ try store.updateTaskFrom(base: task, edited: edited) }) != nil else { return false }
        reloadTasks()
        return true
    }

    /// The parent, unless it's archived.
    func loadedParent(of task: TaskItem) -> TaskItem? {
        task.parentId.flatMap { loadedParents[$0] }
    }

    /// Whether the parent's card stands for this subtask while subtasks are hidden. An open subtask of a finished
    /// parent, or of one still in the backlog, keeps its card: that lane can be out of sight.
    func isOnParentOnly(_ task: TaskItem) -> Bool {
        guard let parent = loadedParent(of: task), matchesFilters(parent) else { return false }
        return parent.status == .todo || parent.status == .doing || parent.status == task.status
    }

    /// The subtasks to list on the item's card, `nil` while they're folded away.
    func unfoldedParts(of task: TaskItem) -> [TaskItem]? {
        guard unfoldedTaskIDs.contains(task.id), subtaskCounts[task.id] != nil else { return nil }
        return tasks.filter { $0.parentId == task.id }
    }

    func toggleUnfolded(_ task: TaskItem) {
        if unfoldedTaskIDs.remove(task.id) == nil { unfoldedTaskIDs.insert(task.id) }
    }

    /// Makes a subtask of a checklist line in the notes, which takes the line out of them.
    func makeSubtask(of task: TaskItem, from step: ChecklistStep) -> Bool {
        guard attempt({ try store.subtaskFromStep(taskId: task.id, step: step) }) != nil else { return false }
        reloadTasks()
        return true
    }

    /// Opens the link sheet at "Part of".
    func chooseParent(of task: TaskItem) {
        isChoosingParent = true
        taskAddingLink = task
    }

    /// Opens the item's panel with the caret in its subtask field.
    func beginSubtask(of task: TaskItem) {
        selectedTaskID = task.id
        isAskedForSubtask = true
    }
}

/// Asked before finishing or archiving an item leaves open subtasks behind. `go` does it and says whether it worked.
struct SubtasksQuestion {
    let task: TaskItem
    let open: Int
    let archives: Bool
    let go: () -> Bool

    private var verb: String { archives ? "Archive" : "Finish" }
    var title: String { "\(verb) “\(task.title)”?" }
    var message: String { open == 1 ? "It has 1 subtask that isn’t done." : "It has \(open) subtasks that aren’t done." }
    var allButton: String { "\(verb) \(open == 1 ? "It" : "Them") Too" }
}

extension AppModel {
    /// Asks what to do with the open subtasks of an item before `go` finishes or archives it. Without any it
    /// answers false, and the caller goes on by itself.
    func asksAboutSubtasks(of task: TaskItem, archives: Bool, go: @escaping () -> Bool) -> Bool {
        let open = attempt { try store.openSubtasks(taskId: task.id) } ?? []
        guard !open.isEmpty else { return false }
        subtasksAsking = SubtasksQuestion(task: task, open: open.count, archives: archives, go: go)
        return true
    }

    /// `all` finishes or archives the open subtasks too.
    func answer(_ question: SubtasksQuestion, all: Bool) {
        subtasksAsking = nil
        guard question.go(), all else { return }
        attempt { try store.closeSubtasks(taskId: question.task.id) }
        reloadTasks()
        reloadPins()
    }

    /// A dropped card, once the question about its subtasks is answered.
    func placeDropped(_ taskID: String, in lane: Lane, at index: Int, change: BoardSwimlaneChange?) -> Bool {
        let swimlane: SwimlaneMove? = switch change {
        case .module(let moduleID): .module(moduleId: moduleID)
        case .priority(let priority): .priority(priority: priority)
        case .label(let fromID, let toID): .label(fromLabelId: fromID, toLabelId: toID)
        case nil: nil
        }
        let moved = attempt {
            try store.moveTaskToSwimlane(id: taskID, laneId: lane.id, index: UInt32(max(index, 0)), swimlane: swimlane)
        }
        reloadTasks()
        return moved != nil
    }
}

/// Offers to finish an item when its last subtask was just done.
struct PartsDoneBar: View {
    let model: AppModel

    var body: some View {
        if let parent = model.partsDone {
            HStack(spacing: 14) {
                Image(systemName: "checklist.checked").foregroundStyle(.tint)
                Text("All subtasks of \(model.identifier(of: parent)) are done")
                    .help(parent.title)
                Button("Finish It Too") {
                    model.partsDone = nil
                    model.setStatus(.done, of: parent)
                }
                .buttonStyle(.plain)
                .fontWeight(.semibold)
                .foregroundStyle(.tint)
                Button("Open") {
                    model.partsDone = nil
                    model.open(parent)
                }
                .buttonStyle(.plain)
            }
            .font(.system(size: 13.5))
            .padding(.horizontal, 18)
            .frame(height: 42)
            .liquidGlass(in: Capsule())
            .shadow(color: .black.opacity(0.18), radius: 14, y: 5)
            // Above Home's bar to undo what was just finished.
            .padding(.bottom, model.destination == .home ? 76 : 24)
            .transition(.move(edge: .bottom).combined(with: .opacity))
            .task(id: parent.id) {
                do { try await Task.sleep(for: .seconds(8)) } catch { return }
                model.partsDone = nil
            }
        }
    }
}

/// How many subtasks are done. On a card, a click lists them there.
struct SubtaskChip: View {
    let count: SubtaskCount
    var isUnfolded = false
    var onUnfold: (() -> Void)?

    var body: some View {
        let chip = Chip {
            Image(systemName: "checklist")
            Text("\(count.done)/\(count.total)").monospacedDigit()
            if onUnfold != nil {
                Image(systemName: "chevron.right")
                    .font(.system(size: 8, weight: .semibold))
                    .rotationEffect(.degrees(isUnfolded ? 90 : 0))
            }
        }
        .foregroundStyle(.secondary)
        .help("\(count.done) of \(count.total) subtasks done")
        .accessibilityLabel("\(count.done) of \(count.total) subtasks done")
        // A tap like the title's, not a button: a card is drawn as one picture while it moves.
        if let onUnfold {
            chip
                .contentShape(Rectangle())
                .onTapGesture(perform: onUnfold)
                .accessibilityAddTraits(.isButton)
        } else {
            chip
        }
    }
}

/// A subtask listed on its parent's card.
struct CardPart: View {
    let part: TaskItem
    let open: () -> Void

    var body: some View {
        HStack(spacing: 6) {
            StatusIcon(status: part.status)
                .font(.system(size: 11))
                .frame(width: 14)
            Text(part.title)
                .font(.system(size: 12))
                .foregroundStyle(part.status == .done ? .secondary : .primary)
                .lineLimit(1)
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: open)
        .help(part.title)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }
}

/// The parts of an item, and a field to add one.
struct TaskSubtasksSection: View {
    static let anchor = "TaskSubtasks"

    let model: AppModel
    let task: TaskItem
    /// Goes up each time the field is asked for.
    let focusRequest: Int
    /// The open checklist lines of the notes, saved or not, and what makes a subtask of one.
    let steps: [ChecklistStep]
    let onStep: (ChecklistStep) -> Void
    @ViewState private var title = ""
    /// The field keeps the keyboard after Return, for the next one.
    @ViewState private var added = 0

    var body: some View {
        let subtasks = model.subtasks(of: task)
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Subtasks")
                    .font(.subheadline.weight(.semibold))
                Spacer()
                if !subtasks.isEmpty {
                    Text("\(subtasks.filter { $0.status == .done }.count) of \(subtasks.count) done")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            ForEach(subtasks, id: \.id) { row($0) }
            HStack(spacing: 6) {
                Image(systemName: "plus")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: 16)
                PlainTextField(
                    placeholder: "Add a subtask", text: $title, focusRequest: focusRequest + added,
                    onSubmit: add,
                    // With nothing typed, Escape closes the panel.
                    onCancel: title.isEmpty ? nil : { title = "" }
                )
            }
            .help("Add Subtask… (⌘J)")
            if !steps.isEmpty {
                Menu("From the Checklist") {
                    ForEach(steps, id: \.line) { step in
                        Button(step.text) { onStep(step) }
                    }
                }
                .glassMenu()
                .controlSize(.small)
                .fixedSize()
                .help("Make a subtask of a checklist line in the notes")
            }
            if !subtasks.isEmpty, model.isShared(model.project(of: task)) {
                Text("The others see these as ordinary work items: what belongs to what stays on this Mac.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .onChange(of: task.id) { title = "" }
    }

    private func row(_ subtask: TaskItem) -> some View {
        Button {
            model.open(subtask)
        } label: {
            HStack(spacing: 6) {
                StatusIcon(status: subtask.status)
                    .font(.system(size: 12))
                    .frame(width: 16)
                Text(model.identifier(of: subtask))
                    .font(.system(size: 11, weight: .medium).monospacedDigit())
                    .foregroundStyle(.secondary)
                Text(subtask.title)
                    .font(.callout)
                    .foregroundStyle(subtask.status == .done ? .secondary : .primary)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(subtask.title)
        .contextMenu {
            Button("Open") { model.open(subtask) }
            Button("Take out of \(model.identifier(of: task))") { model.setParent(of: subtask, to: nil) }
        }
    }

    private func add() {
        if model.addSubtask(to: task, title: title) { title = "" }
        added += 1
    }
}

/// The parent in the task panel, with what can be done about it.
struct ParentMenu: View {
    let model: AppModel
    let task: TaskItem

    var body: some View {
        let parent = model.parent(of: task)
        Menu {
            if let parent {
                Text(parent.title)
                // An archived one has no card to go to.
                if parent.archivedAt == nil {
                    Button("Open \(model.identifier(of: parent))") { model.open(parent) }
                }
            }
            Button("Change Parent…") { model.chooseParent(of: task) }
            Button("Remove Parent") { model.setParent(of: task, to: nil) }
        } label: {
            Text(parent.map { model.identifier(of: $0) + ($0.archivedAt == nil ? "" : " (archived)") } ?? "None")
        }
        .glassMenu()
        .controlSize(.small)
        .help(parent?.title ?? "")
        .accessibilityLabel("Parent")
    }
}
