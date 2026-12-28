import OpenBoardCore
import SwiftUI

private let updateQuestion = "Once a day, Mugen can ask GitHub if there’s a new version. It says nothing about you."

/// Above the projects in the sidebar: the question whether Mugen may look, or the version that is out.
struct UpdateCard: View {
    let model: AppModel

    var body: some View {
        if model.asksAboutUpdates {
            card {
                Text("Tell you about updates?").fontWeight(.semibold)
                Text(updateQuestion)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Button("Yes") { model.allowUpdateChecks(true) }.glassButton(prominent: true)
                    Button("No") { model.allowUpdateChecks(false) }.glassButton()
                }
            }
        } else if let new = model.newVersion {
            card {
                HStack {
                    Text("Mugen \(new.version) is available").fontWeight(.semibold)
                    Spacer(minLength: 4)
                    Button { model.hideNewVersion() } label: { Image(systemName: "xmark").font(.caption) }
                        .buttonStyle(.plain)
                        .foregroundStyle(.secondary)
                        .help("Hide until the next version")
                        .accessibilityLabel("Hide until the next version")
                }
                Button("What’s New…") { model.versionBeingRead = new }.glassButton()
            }
        }
    }

    private func card(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8, content: content)
            .controlSize(.small)
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.primary.opacity(0.07), in: RoundedRectangle(cornerRadius: 10))
            .padding(.horizontal, 12)
            .padding(.top, 6)
    }
}

/// What a version brings, and the way to its download.
struct WhatsNewSheet: View {
    let version: NewVersion
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Mugen \(version.version)").font(.title2.bold())
            MarkdownEditor(text: .constant(version.notes.isEmpty ? "This version has no notes." : version.notes),
                           maxHeight: 360, isEditable: false)
            Text("Download it, quit Mugen, and install it the way you installed this one.")
                .font(.callout)
                .foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .glassButton()
                Button("Download") {
                    if let url = URL(string: version.page) { NSWorkspace.shared.open(url) }
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .glassButton(prominent: true)
            }
        }
        .padding(20)
        .frame(width: 520)
    }
}

struct UpdatePrompts: ViewModifier {
    @Bindable var model: AppModel

    func body(content: Content) -> some View {
        content.sheet(item: $model.versionBeingRead) { WhatsNewSheet(version: $0) }
    }
}

/// Settings › General: the switch, what is known, and Check Now.
struct UpdateSettings: View {
    let model: AppModel
    @ViewState private var shown: NewVersion?

    var body: some View {
        Section("Updates") {
            if let update = model.update, !update.current.isEmpty {
                Toggle(isOn: Binding(get: { update.permission == .yes }, set: { model.allowUpdateChecks($0) })) {
                    Text(SettingEntry.updates.title)
                    Text(updateQuestion)
                }
                .settingAnchor(.updates)
                LabeledContent {
                    if let new = update.newVersion {
                        Button("What’s New…") { shown = new }
                    } else {
                        Button("Check Now") { model.checkForUpdate() }.disabled(model.isCheckingForUpdate)
                    }
                } label: {
                    Text(told(update))
                    if let problem = model.updateProblem { Text(problem) }
                }
                .sheet(item: $shown) { WhatsNewSheet(version: $0) }
            } else {
                Text("This Mugen was built from source, so it can’t tell which version is newer.")
                    .foregroundStyle(.secondary)
                    .settingAnchor(.updates)
            }
        }
    }

    private func told(_ update: UpdateState) -> String {
        if model.isCheckingForUpdate { return "Checking…" }
        if let new = update.newVersion { return "This is \(update.current). Mugen \(new.version) is available." }
        return update.checkedAt > 0 ? "This is \(update.current), the latest when last checked." : "This is Mugen \(update.current)."
    }
}

/// Settings › General: whether typing `mugen` works, and the button that makes it so.
struct CommandSettings: View {
    @ViewState private var setup: CommandSetup?
    @ViewState private var problem: String?
    @ViewState private var isInstalling = false

    var body: some View {
        Section("Command") {
            LabeledContent {
                if let setup {
                    if setup.state == .missing {
                        Button("Install") { install() }.disabled(isInstalling)
                    } else {
                        Image(systemName: setup.state == .ready ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                            .foregroundStyle(setup.state == .ready ? .green : .orange)
                            .accessibilityLabel(setup.state == .ready ? "Ready" : "Needs attention")
                    }
                } else {
                    ProgressView().controlSize(.small)
                }
            } label: {
                Text(SettingEntry.command.title)
                Text(problem ?? setup?.line ?? "Looking…").textSelection(.enabled)
            }
            .settingAnchor(.command)
            if let fix = setup?.fix, !fix.isEmpty {
                LabeledContent {
                    Button("Copy") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(fix, forType: .string)
                    }
                } label: {
                    Text(fix).font(.callout.monospaced()).textSelection(.enabled)
                }
            }
        }
        // It asks the login shell for its PATH, which can take a moment.
        .task { if setup == nil { setup = try? await offMain { commandSetup() } } }
    }

    private func install() {
        isInstalling = true
        problem = nil
        Task {
            do {
                setup = try await offMain { try installCommand() }
            } catch {
                problem = error.userMessage
            }
            isInstalling = false
        }
    }
}
