import OpenBoardCore
import SwiftUI

/// Settings › Agents: the AI tools on this Mac, the one projects use, and commands of your own.
struct AgentsSettings: View {
    let model: AppModel?
    @ViewState private var isAdding = false
    @ViewState private var removing: AgentTool?

    var body: some View {
        Form {
            if let agents = model?.agents {
                Section {
                    list(agents)
                        .settingAnchor(.agentTools)
                    HStack {
                        Button("Add Command…") { isAdding = true }
                        Spacer()
                        if agents.isLooking { ProgressView().controlSize(.small) }
                        Button("Look Again") { Task { await agents.look(again: true) } }
                            .disabled(agents.isLooking)
                    }
                } header: {
                    Text(SettingEntry.agentTools.title)
                } footer: {
                    note("Mugen starts these programs with your own sign-in to each. Whether you’re signed in shows once one runs.")
                }
                Section {
                    AgentPicker(title: SettingEntry.defaultAgent.title, none: "None", profiles: agents.profiles,
                                selection: Binding(get: { agents.defaultID }, set: { agents.setDefault($0) }))
                        .settingAnchor(.defaultAgent)
                } footer: {
                    note("A project can use another one: choose it in its Project Settings. These settings stay on this Mac.")
                }
            } else {
                Text("Your data could not be opened.")
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .task { await model?.agents.look(again: false) }
        .sheet(isPresented: $isAdding) {
            if let agents = model?.agents { AddAgentSheet(agents: agents) }
        }
        .confirmationDialog(
            "Remove \(removing?.name ?? "this command")?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            presenting: removing
        ) { tool in
            Button("Remove", role: .destructive) { model?.agents.remove(tool) }
        } message: { _ in
            Text("Projects that use it go back to the default. The program itself stays.")
        }
    }

    @ViewBuilder
    private func list(_ agents: AgentModel) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            if let problem = agents.problem {
                Text(problem).foregroundStyle(.orange)
            }
            if agents.tools.isEmpty && agents.isLooking {
                Text("Looking for agents…").foregroundStyle(.secondary)
            }
            ForEach(agents.tools, id: \.id) { tool in
                HStack(spacing: 10) {
                    Image(systemName: symbol(tool))
                        .foregroundStyle(color(tool))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(tool.name)
                        Text(tool.status)
                            .font(.caption)
                            .foregroundStyle(tool.state == .notWorking ? Color.orange : .secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        if tool.state != .missing {
                            Text(verbatim: tool.program)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .textSelection(.enabled)
                                .help(tool.program)
                        }
                    }
                    Spacer(minLength: 0)
                    if tool.isCustom {
                        Button("Remove…") { removing = tool }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func symbol(_ tool: AgentTool) -> String {
        switch tool.state {
        case .installed: "checkmark.circle.fill"
        case .missing: "circle.dashed"
        case .notWorking: "exclamationmark.triangle.fill"
        }
    }

    private func color(_ tool: AgentTool) -> Color {
        switch tool.state {
        case .installed: .green
        case .missing: .secondary
        case .notWorking: .orange
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Every agent under a first choice for none of them.
private struct AgentPicker: View {
    let title: String
    let none: String
    let profiles: [AgentProfile]
    @Binding var selection: String?

    var body: some View {
        Picker(title, selection: $selection) {
            Text(none).tag(String?.none)
            Divider()
            ForEach(profiles, id: \.id) { Text($0.name).tag(Optional($0.id)) }
        }
    }
}

/// The agent part of Project Settings. It saves at once: it's this Mac's choice, not the project's.
struct ProjectAgentSection: View {
    let model: AppModel
    let projectID: String
    @ViewState private var agent: String?

    var body: some View {
        Section {
            AgentPicker(title: "Agent", none: "Default (\(model.agents.name(of: model.agents.defaultID) ?? "none"))",
                        profiles: model.agents.profiles,
                        selection: Binding(get: { agent }, set: { choose($0) }))
        } footer: {
            Text(model.agents.problem ?? "The AI tool this project uses on this Mac. Settings › Agents shows what is installed.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onAppear {
            model.agents.problem = nil
            model.agents.reload()
            agent = model.agents.agent(of: projectID)
        }
    }

    private func choose(_ id: String?) {
        model.agents.setAgent(id, of: projectID)
        agent = model.agents.agent(of: projectID)
    }
}

private struct AddAgentSheet: View {
    let agents: AgentModel
    @Environment(\.dismiss) private var dismiss
    @ViewState private var draft = AgentDraft()
    @ViewState private var problem: String?

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section("Add Command") {
                    TextField("Name", text: $draft.name, prompt: Text("My Agent"))
                    TextField("Program", text: $draft.program, prompt: Text("my-agent, or the full path to it"))
                }
                Section {
                    arguments("Start with a brief", $draft.open)
                    arguments("Work without a window", $draft.headless)
                    arguments("Resume a session", $draft.resume)
                    arguments("Print the version", $draft.version)
                } header: {
                    Text("Arguments")
                } footer: {
                    Text(verbatim: "One argument per line. {brief} is where the brief goes, and {session} the session to resume. Leave empty what it can’t do.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                if let problem {
                    Text(problem).foregroundStyle(.orange)
                }
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Add", action: add)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!draft.isComplete)
            }
            .padding()
        }
        .frame(width: 520, height: 500)
    }

    private func arguments(_ title: String, _ text: Binding<String>) -> some View {
        TextField(title, text: text, prompt: Text("None"), axis: .vertical)
            .lineLimit(1...4)
            .font(.body.monospaced())
    }

    private func add() {
        do {
            _ = try agents.hub.saveProfile(profile: draft.profile)
            dismiss()
            Task { await agents.look(again: false) }
        } catch {
            problem = error.userMessage
        }
    }
}
