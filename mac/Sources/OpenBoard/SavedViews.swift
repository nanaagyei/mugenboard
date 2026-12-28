import OpenBoardCore
import SwiftUI

/// The views in a project's sidebar page, those of all projects last.
struct ViewsSection: View {
    let model: AppModel
    let project: Project

    var body: some View {
        let views = model.views(forProject: project.id)
        if !views.isEmpty {
            SidebarSection(model: model, id: "views", title: "Views") {
                ForEach(views) { view in
                    SidebarRow(
                        title: view.name,
                        symbol: view.isPartial ? "exclamationmark.triangle" : "line.3.horizontal.decrease",
                        detail: view.projectId == nil ? "All projects" : nil,
                        isSelected: model.openView?.id == view.id
                    ) {
                        model.show(view)
                    }
                    .help(view.isPartial ? AppModel.partialViewNote : view.name)
                    .contextMenu { ViewMenu(model: model, view: view, views: views) }
                }
            }
        }
    }
}

private struct ViewMenu: View {
    let model: AppModel
    let view: SavedView
    let views: [SavedView]

    var body: some View {
        Button("Rename View…") { model.viewBeingSaved = ViewDraft(view: view) }
        if model.canUseFilter(for: view) {
            Button("Use the Filter That Is On") { model.useFilter(for: view) }
        }
        Divider()
        Button("Move Up") { model.move(view, by: -1, in: views) }
            .disabled(!model.canMove(view, by: -1, in: views))
        Button("Move Down") { model.move(view, by: 1, in: views) }
            .disabled(!model.canMove(view, by: 1, in: views))
        Divider()
        Button("Delete View…", role: .destructive) { model.viewPendingDeletion = view }
    }
}

/// What a view of all projects shows now, project by project.
struct SavedViewPage: View {
    let model: AppModel

    var body: some View {
        if let view = model.openView {
            let found = tasks(of: view)
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(verbatim: view.name).font(.largeTitle.weight(.semibold))
                        Text("\(found.count == 1 ? "1 work item" : "\(found.count) work items") in all projects")
                            .foregroundStyle(.secondary)
                    }
                    if view.isPartial {
                        Label(AppModel.partialViewNote, systemImage: "exclamationmark.triangle").foregroundStyle(.secondary)
                    }
                    if found.isEmpty {
                        ContentUnavailableView("Nothing Matches Right Now", systemImage: "line.3.horizontal.decrease")
                    }
                    ForEach(model.projects.filter { project in found.contains { $0.projectId == project.id } }, id: \.id) { project in
                        VStack(alignment: .leading, spacing: 6) {
                            Text(verbatim: project.name).font(.headline)
                            LazyVStack(spacing: 0) {
                                ForEach(found.filter { $0.projectId == project.id }, id: \.id) { task in
                                    HomeRow(model: model, task: task, showsProjectName: false, showsProject: false)
                                }
                            }
                        }
                        .padding(14)
                        .liquidGlass(in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    }
                }
                .padding(28)
                .frame(maxWidth: 1100, alignment: .leading)
            }
        } else {
            ContentUnavailableView("This View Was Deleted", systemImage: "line.3.horizontal.decrease")
        }
    }

    private func tasks(of view: SavedView) -> [TaskItem] {
        _ = model.storeRevision
        return (try? model.store.viewTasks(id: view.id)) ?? []
    }
}

/// Names a new view, or renames one.
struct SaveViewSheet: View {
    let model: AppModel
    @ViewState var draft: ViewDraft
    @Environment(\.dismiss) private var dismiss

    init(model: AppModel, draft: ViewDraft) {
        self.model = model
        _draft = State(initialValue: draft)
    }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    TextField("Name", text: $draft.view.name, prompt: Text("My bugs"))
                    if draft.isNew, draft.everywhere != nil {
                        Picker("Shows", selection: $draft.isForAll) {
                            Text("This Project").tag(false)
                            Text("All Projects").tag(true)
                        }
                    }
                } footer: {
                    if draft.isNew { Text(note).foregroundStyle(.secondary) }
                }
            }
            .formStyle(.grouped)
            SheetButtons(isNew: false, canSave: !draft.view.name.trimmingCharacters(in: .whitespaces).isEmpty) {
                if model.save(draft) { dismiss() }
            }
        }
        .frame(width: 420)
        .fixedSize(horizontal: false, vertical: true)
    }

    private var note: String {
        draft.everywhere == nil
            ? "Keeps the filter that is on, for this project: its labels, modules, and people aren’t in the others."
            : "Keeps the filter that is on, under Views in the sidebar."
    }
}

/// Words the title, notes, or id of an item must have to show on the board.
struct FilterWordsSheet: View {
    let model: AppModel
    @ViewState var words: String
    @Environment(\.dismiss) private var dismiss

    init(model: AppModel) {
        self.model = model
        _words = State(initialValue: model.filter.words)
    }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section {
                    TextField("Words", text: $words, prompt: Text("header phone"))
                } footer: {
                    Text("Shows the items with all of these words in the title, the notes, or the ID.").foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)
            SheetButtons(isNew: false, canSave: true) {
                model.filter.words = words.trimmingCharacters(in: .whitespacesAndNewlines)
                dismiss()
            }
        }
        .frame(width: 420)
        .fixedSize(horizontal: false, vertical: true)
    }
}

struct ViewPrompts: ViewModifier {
    @Bindable var model: AppModel

    func body(content: Content) -> some View {
        content
            .sheet(item: $model.viewBeingSaved) { SaveViewSheet(model: model, draft: $0) }
            .sheet(isPresented: $model.isFilteringByWords) { FilterWordsSheet(model: model) }
            .confirmationDialog(
                "Delete the “\(model.viewPendingDeletion?.name ?? "")” view?",
                isPresented: Binding(get: { model.viewPendingDeletion != nil }, set: { if !$0 { model.viewPendingDeletion = nil } }),
                presenting: model.viewPendingDeletion
            ) { view in
                Button("Delete View", role: .destructive) { model.delete(view) }
            } message: { _ in
                Text("The work items it shows stay as they are.")
            }
    }
}
