import AppKit
import OpenBoardCore
import SwiftUI

struct PlanningSheet: View {
    let model: AppModel
    let project: Project
    @Environment(\.dismiss) private var dismiss
    @ViewState private var choices: [HelperChoice] = []
    @ViewState private var provider: AiProvider?
    @ViewState private var kind = "break"
    @ViewState private var source = ""
    @ViewState private var input = ""
    @ViewState private var busy = false
    @ViewState private var message = ""
    @ViewState private var usage = ""
    @ViewState private var rows: [PlanRow] = []
    @ViewState private var token = ""
    @ViewState private var undo = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Planning Helpers").font(.title2.bold())
            if !message.isEmpty {
                Text(message).foregroundStyle(.secondary)
            }
            if !undo.isEmpty {
                HStack {
                    Text("Added to To Do.")
                    Button("Undo") { undoAddition() }.glassButton()
                }
            } else if rows.isEmpty {
                if !choices.isEmpty { requestForm.disabled(busy) }
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        ForEach(rows.indices, id: \.self) { index in
                            suggestion(index)
                        }
                    }
                }
                .frame(height: 340)
                if !usage.isEmpty { Text(verbatim: usage).font(.caption).foregroundStyle(.secondary) }
            }
            HStack {
                Button("Close") { dismiss() }.keyboardShortcut(.cancelAction).glassButton()
                Spacer()
                if busy {
                    ProgressView().controlSize(.small)
                } else if !rows.isEmpty && undo.isEmpty {
                    Button("Copy Selected") { copySelected() }.glassButton()
                    if !token.isEmpty {
                        Button("Add Selected") { add() }.glassButton()
                    }
                }
            }
        }
        .padding(24)
        .frame(width: 560)
        .onAppear {
            do {
                choices = try model.store.planningHelpers(project: project.id)
                provider = try model.store.aiProviders().first(where: { $0.active })
                source = model.selectedTask?.id ?? ""
            } catch {
                message = error.userMessage
            }
        }
    }

    private var requestForm: some View {
        VStack(alignment: .leading, spacing: 12) {
            Picker("Helper", selection: $kind) {
                ForEach(choices, id: \.kind) { Text($0.label).tag($0.kind) }
            }
            if kind == "break" {
                Picker("Task", selection: $source) {
                    Text("Choose an open task").tag("")
                    ForEach(model.tasks.filter { $0.status != .done }, id: \.id) { task in
                        Text("\(model.identifier(of: task)) · \(task.title)").tag(task.id)
                    }
                }
            } else if kind == "draft" || kind == "ask" {
                TextField(kind == "draft" ? "Write a rough line" : "Ask a question", text: $input, axis: .vertical)
            }
            if let provider, let helper = choices.first(where: { $0.kind == kind }) {
                Text("Send \(helper.notice) to \(provider.name) (\(provider.model))? Review the answer before using it.")
                Button("Send and Preview") { preview(provider.id) }.glassButton()
            } else {
                Text("Choose a provider in Settings › Agents first.")
            }
        }
    }

    private func suggestion(_ index: Int) -> some View {
        VStack(alignment: .leading) {
            Toggle("Include \(index + 1)", isOn: $rows[index].selected)
            TextField("Title", text: $rows[index].title)
            TextEditor(text: $rows[index].notes).frame(minHeight: 90)
            if !rows[index].blocks.isEmpty {
                Text("Blocks \(rows[index].blocks.map { String($0) }.joined(separator: ", "))")
            }
            ForEach(rows[index].references, id: \.self) { id in
                Button(id) {
                    if let task = model.tasks.first(where: { model.identifier(of: $0) == id }) {
                        dismiss()
                        model.open(task)
                    }
                }.glassButton()
            }
        }
    }

    private func preview(_ providerID: String) {
        let store = model.store
        let projectID = project.id
        let (helper, task, prompt) = (kind, source, input)
        busy = true
        message = ""
        Task {
            defer { busy = false }
            do {
                let result = try await Task.detached {
                    try store.plan(project: projectID, provider: providerID, kind: helper, source: task, input: prompt)
                }.value
                rows = result.rows
                token = result.token
                message = result.warning
                usage = result.usage
            } catch {
                message = error.userMessage
            }
        }
    }

    private func copySelected() {
        let text = rows.filter(\.selected).map { row in
            [row.title, row.notes, row.references.joined(separator: ", ")].joined(separator: "\n")
        }.joined(separator: "\n\n")
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    private func add() {
        do {
            undo = try model.store.addPlan(token: token, rows: rows)
            message = ""
            model.reloadTasks()
        } catch {
            message = error.userMessage
        }
    }

    private func undoAddition() {
        do {
            try model.store.undoPlan(token: undo)
            model.reloadTasks()
            dismiss()
        } catch {
            message = error.userMessage
        }
    }
}
