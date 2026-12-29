import OpenBoardCore
import SwiftUI

/// Settings › Agents: the AI tools on this Mac, the one projects use, and commands of your own.
struct AgentsSettings: View {
    let model: AppModel?
    @ViewState private var isAdding = false
    @ViewState private var removing: AgentTool?
    @ViewState private var terminal = ""

    var body: some View {
        Form {
            if let agents = model?.agents {
                if let model { ProviderSettings(store: model.store) }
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
                Section {
                    TextField(SettingEntry.agentTerminal.title, text: $terminal, prompt: Text("Terminal"))
                        .onChange(of: terminal) { if terminal != agents.terminal { agents.setTerminal(terminal) } }
                        .settingAnchor(.agentTerminal)
                    Toggle(SettingEntry.agentOffer.title, isOn: Binding(
                        get: { agents.offersStart }, set: { agents.setOffersStart($0) }))
                        .settingAnchor(.agentOffer)
                } header: {
                    Text("Starting")
                } footer: {
                    note("Give an app’s name, such as iTerm, or leave it empty for the app that opens scripts. Nothing starts before you’ve seen the brief and chosen Start.")
                }
                .onAppear { terminal = agents.terminal }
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
    @ViewState private var lines = ""
    @ViewState private var checks = ""

    var body: some View {
        Section {
            AgentPicker(title: "Agent", none: "Default (\(model.agents.name(of: model.agents.defaultID) ?? "none"))",
                        profiles: model.agents.profiles,
                        selection: Binding(get: { agent }, set: { choose($0) }))
            TextField("Lines for the brief", text: $lines, prompt: Text("What every agent here should know"), axis: .vertical)
                .lineLimit(1...6)
                .onChange(of: lines) { model.agents.setBriefLines(lines, of: projectID) }
            TextField("Checks", text: $checks, prompt: Text(verbatim: "cargo test"), axis: .vertical)
                .lineLimit(1...6)
                .font(.body.monospaced())
                .onChange(of: checks) { model.agents.setCheckLines(checks, of: projectID) }
                .help("Commands that check an agent’s work, one per line. They run in the branch’s folder when an agent says it’s finished, for up to 10 minutes each.")
        } footer: {
            Text(model.agents.problem ?? "The AI tool this project uses, what you add to every brief, and the commands that check its work, one per line. All stay on this Mac. Settings › Agents shows what is installed.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onAppear {
            model.agents.problem = nil
            model.agents.reload()
            agent = model.agents.agent(of: projectID)
            lines = model.agents.briefLines(of: projectID)
            checks = model.agents.checkLines(of: projectID)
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

/// Shows the brief, the agent, and the branch, and starts the agent in the person's terminal. The
/// brief is sent as it is shown here.
struct StartAgentSheet: View {
    let model: AppModel
    let task: TaskItem
    @ViewState private var choice = Choice()
    @ViewState private var isOffline = false
    @ViewState private var isWorking = false
    /// The choice the brief below was written for, and the brief.
    @ViewState private var written: (choice: Choice, brief: String)?
    @ViewState private var problem: String?
    @Environment(\.dismiss) private var dismiss

    private struct Choice: Equatable {
        var agent = ""
        var branch = ""

        var trimmed: Choice {
            Choice(agent: agent, branch: branch.trimmingCharacters(in: .whitespaces))
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Start with Agent on \(model.identifier(of: task))").font(.headline)
            Group {
                Picker("Agent", selection: $choice.agent) {
                    ForEach(model.agents.profiles, id: \.id) { Text($0.name).tag($0.id) }
                }
                LabeledContent("Branch") {
                    TextField("Branch", text: $choice.branch)
                        .labelsHidden()
                        .textFieldStyle(.roundedBorder)
                        .font(.body.monospaced())
                }
                Toggle("Start from what is already here, without fetching", isOn: $isOffline)
                    .help("For when you’re offline. The branch may miss the newest commits.")
            }
            .disabled(isWorking)
            Text("What the agent will read").font(.subheadline.weight(.semibold))
            ScrollView {
                Text(verbatim: written?.brief ?? "")
                    .font(.callout)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            .frame(height: 280)
            .background(Color(nsColor: .textBackgroundColor), in: .rect(cornerRadius: 8))
            .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
            Text("Read it before you start: other people may have written parts of the task. Your terminal opens in the branch’s folder, and the agent asks before it acts the way it always does.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let problem {
                Label {
                    Text(problem).fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                }
            }
            HStack {
                if isWorking {
                    ProgressView().controlSize(.small)
                    Text(isOffline ? "Making the branch…" : "Getting the newest commits…").foregroundStyle(.secondary)
                }
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Start", action: start)
                    .keyboardShortcut(.defaultAction)
                    .disabled(isWorking || written?.choice != choice.trimmed)
            }
        }
        .padding(20)
        .frame(width: 560)
        .onAppear(perform: suggest)
        .task(id: choice) { await write() }
    }

    private func suggest() {
        model.agents.reload()
        do {
            let suggested = try model.agents.hub.suggestedAgent(projectId: task.projectId)
            choice = Choice(agent: suggested ?? model.agents.profiles.first?.id ?? "",
                            branch: try model.gitHub.hub.suggestedBranch(taskId: task.id))
        } catch {
            problem = error.userMessage
        }
    }

    /// Writes the brief once typing pauses. It asks Git about the branch, so not on the main thread.
    private func write() async {
        let wanted = choice.trimmed
        guard !wanted.agent.isEmpty else { return }
        if written != nil { try? await Task.sleep(for: .milliseconds(250)) }
        guard !Task.isCancelled else { return }
        let hub = model.agents.hub, id = task.id
        do {
            let brief = try await offMain { try hub.brief(taskId: id, agent: wanted.agent, branch: wanted.branch) }
            guard !Task.isCancelled else { return }
            written = (wanted, brief)
            problem = nil
        } catch {
            guard !Task.isCancelled else { return }
            written = nil
            problem = error.userMessage
        }
    }

    private func start() {
        guard let written, written.choice == choice.trimmed else { return }
        let start = AgentStart(taskId: task.id, agent: written.choice.agent, branch: written.choice.branch,
                               offline: isOffline, brief: written.brief)
        isWorking = true
        problem = nil
        Task {
            do {
                try await model.agents.start(start)
                model.reload()
                dismiss()
            } catch {
                model.reload()
                problem = error.userMessage
            }
            isWorking = false
        }
    }
}
