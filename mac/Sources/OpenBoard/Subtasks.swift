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

struct SubtaskChip: View {
    let count: SubtaskCount

    var body: some View {
        Chip {
            Image(systemName: "checklist")
            Text("\(count.done)/\(count.total)").monospacedDigit()
        }
        .foregroundStyle(.secondary)
        .help("\(count.done) of \(count.total) subtasks done")
        .accessibilityLabel("\(count.done) of \(count.total) subtasks done")
    }
}

/// The parts of an item, and a field to add one.
struct TaskSubtasksSection: View {
    static let anchor = "TaskSubtasks"

    let model: AppModel
    let task: TaskItem
    /// Goes up each time the field is asked for.
    let focusRequest: Int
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
