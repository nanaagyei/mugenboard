import Foundation
import OpenBoardCore

/// Saved views: a filter with a name. The core decides what one shows, here and in the other apps.
extension SavedView: Identifiable {}

extension TaskFilter {
    static let none = TaskFilter(labelIds: [], moduleIds: [], priorities: [], kinds: [], statuses: [], due: [], people: [],
                                 blocked: false, words: "")
}

extension DueWindow {
    static let all: [DueWindow] = [.late, .today, .week, .noDate]

    var title: String {
        switch self {
        case .late: "Late"
        case .today: "Today"
        case .week: "In the Next 7 Days"
        case .noDate: "No Due Date"
        }
    }
}

/// The view a sheet is naming.
struct ViewDraft: Identifiable {
    /// As saved for this project, or the saved one when it's being renamed.
    var view: SavedView
    /// The filter as every project can use it, or nil when it needs this project's labels, modules, or people.
    var everywhere: TaskFilter?
    var isForAll = false

    var id: String { view.id }
    var isNew: Bool { view.id.isEmpty }
}

extension AppModel {
    static let partialViewNote = "A label, module, or person of this view is gone. Set its filter again, or delete it."

    /// A project's views, then those of all projects.
    func views(forProject projectID: String) -> [SavedView] {
        if projectID == selectedProject?.id { return views }
        _ = storeRevision
        return (try? store.views(projectId: projectID)) ?? []
    }

    func show(_ view: SavedView) {
        guard let projectID = view.projectId else {
            destination = .view(view.id)
            return
        }
        destination = .project(projectID)
        projectTab = .workItems
        defaults.set((view.isList ? WorkLayout.list : .kanban).rawValue, forKey: SettingKey.workLayout)
        filter = view.filter
    }

    var canSaveView: Bool {
        selectedProject != nil && projectTab == .workItems && hasActiveFilters
    }

    private var showsList: Bool {
        defaults.string(forKey: SettingKey.workLayout) == WorkLayout.list.rawValue
    }

    func beginSavingView() {
        guard canSaveView, let project = selectedProject else { return }
        let view = SavedView(id: "", projectId: project.id, name: "", filter: filter, isList: showsList, isPartial: false)
        viewBeingSaved = ViewDraft(view: view, everywhere: filterForAllProjects)
    }

    /// The person here has another id in every project, so there they are "me".
    private var filterForAllProjects: TaskFilter? {
        var filter = filter
        filter.people = filter.people.map { id in people.contains { $0.id == id && $0.isMe } ? "me" : id }
        let isAnywhere = filter.labelIds.isEmpty && filter.moduleIds.isEmpty
            && filter.people.allSatisfy { $0.isEmpty || $0 == "me" }
        return isAnywhere ? filter : nil
    }

    /// False when the core refused it (the name is taken), which shows as an error.
    func save(_ draft: ViewDraft) -> Bool {
        var view = draft.view
        if draft.isForAll, let everywhere = draft.everywhere {
            view.projectId = nil
            view.filter = everywhere
        }
        guard let saved = attempt({ try store.saveView(view: view) }) else { return false }
        reloadTasks()
        if draft.isNew { show(saved) }
        return true
    }

    /// Whether the filter that is on could become the filter of `view`.
    func canUseFilter(for view: SavedView) -> Bool {
        canSaveView && view.projectId == selectedProject?.id && openView?.id != view.id
    }

    func useFilter(for view: SavedView) {
        var changed = view
        changed.filter = filter
        changed.isList = showsList
        attempt { try store.saveView(view: changed) }
        reloadTasks()
    }

    /// Up or down among the views of the same project, or of all projects.
    func canMove(_ view: SavedView, by step: Int, in views: [SavedView]) -> Bool {
        let places = views.filter { $0.projectId == view.projectId }
        guard let index = places.firstIndex(where: { $0.id == view.id }) else { return false }
        return places.indices.contains(index + step)
    }

    func move(_ view: SavedView, by step: Int, in views: [SavedView]) {
        let places = views.filter { $0.projectId == view.projectId }
        guard canMove(view, by: step, in: views), let index = places.firstIndex(where: { $0.id == view.id }) else { return }
        attempt { try store.moveView(id: view.id, index: UInt32(index + step)) }
        reloadTasks()
    }

    func delete(_ view: SavedView) {
        attempt { try store.deleteView(id: view.id) }
        if destination == .view(view.id) { destination = .home }
        reloadTasks()
    }
}
