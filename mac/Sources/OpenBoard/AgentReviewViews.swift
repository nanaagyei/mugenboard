import AppKit
import OpenBoardCore
import SwiftUI

extension AgentCheckSummary {
    /// "Checks failed", or nothing for a project without checks.
    var title: String? {
        switch self {
        case .none: nil
        case .due, .running: "Checks running"
        case .held: "Checks not run"
        case .passed: "Checks passed"
        case .failed: "Checks failed"
        }
    }

    var color: Color {
        switch self {
        case .none, .due, .running: .secondary
        case .held, .failed: .orange
        case .passed: .green
        }
    }
}

extension AgentCheckState {
    var title: String {
        switch self {
        case .waiting: "Not run"
        case .running: "Running…"
        case .passed: "Passed"
        case .failed: "Failed"
        case .timedOut: "Took too long"
        }
    }

    var symbol: String {
        switch self {
        case .waiting: "circle"
        case .running: "hourglass"
        case .passed: "checkmark.circle.fill"
        case .failed, .timedOut: "exclamationmark.triangle.fill"
        }
    }

    var color: Color {
        switch self {
        case .waiting, .running: .secondary
        case .passed: .green
        case .failed, .timedOut: .orange
        }
    }
}

extension AgentReview {
    /// What changed in the task as the start of a comment, for the person to edit. Empty when nothing did.
    var changesAsComment: String {
        guard !taskChanges.isEmpty else { return "" }
        return taskChanges.reduce(into: "The task changed while you worked:\n") { text, line in
            text += "- \(line.kind == .removed ? "Not any more" : "New"): \(line.text)\n"
        }
    }
}

/// Looking at what an agent did once it says it's finished: its summary, the project's checks, and the
/// changed lines of each file. Then Accept, Ask for Changes, or Discard.
struct AgentReviewSheet: View {
    /// What the bottom of the sheet asks for.
    private enum Step { case looking, committing, asking }

    let model: AppModel
    let run: AgentRun
    @ViewState private var review: AgentReview?
    @ViewState private var path: String?
    @ViewState private var lines: [AgentDiffLine]?
    @ViewState private var linesProblem: String?
    @ViewState private var step = Step.looking
    @ViewState private var message = ""
    @ViewState private var comment = ""
    /// The changes of the task as they were put into the comment, which the person may have edited since.
    @ViewState private var prefilled = ""
    /// The height of what stands above the changed files.
    @ViewState private var heightAbove = 0.0
    @ViewState private var changesHeight = 0.0
    @ViewState private var doing: String?
    @ViewState private var problem: String?
    @ViewState private var isDiscarding = false
    @ViewState private var isChecking = false
    @FocusState private var isWriting: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            header
            if let review {
                looking(at: review)
            } else if problem == nil {
                ProgressView("Looking at what changed…").frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                Spacer()
            }
            if let problem {
                Label {
                    Text(verbatim: problem).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                }
            }
            switch step {
            case .looking: decisions
            case .committing: committing
            case .asking: asking
            }
        }
        .padding(20)
        .frame(width: 900, height: 660)
        .task { await watch() }
        .task(id: path) { await readLines() }
        .onChange(of: review?.taskChanges) { if step == .asking { prefill() } }
        .confirmationDialog("Discard this work?", isPresented: $isDiscarding) {
            Button("Discard", role: .destructive) {
                decide("Removing the folder…") { try $0.discard(runId: $1) }
            }
        } message: {
            Text(verbatim: discardMessage)
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                if let task = model.tasks.first(where: { $0.id == run.taskId }) {
                    Text(model.identifier(of: task)).font(.callout.monospaced()).foregroundStyle(.secondary)
                    Text(verbatim: task.title).font(.headline).lineLimit(1)
                }
                Spacer()
                Text(verbatim: run.branch)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(run.branch)
                Button {
                    NSWorkspace.shared.open(URL(filePath: run.folder, directoryHint: .isDirectory))
                } label: {
                    Image(systemName: "folder")
                }
                .glassButton(circle: true)
                .controlSize(.small)
                .help("Open its folder, \(run.folder)")
                .accessibilityLabel("Open its folder")
            }
        }
    }

    /// Scrolls when it's more than fits, so the comment and the buttons below keep their room.
    private func looking(at review: AgentReview) -> some View {
        GeometryReader { space in
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    VStack(alignment: .leading, spacing: 12) {
                        if !run.summary.isEmpty {
                            MarkdownEditor(text: .constant(run.summary), maxHeight: 200, isEditable: false, imagePath: model.noteImagePath)
                        }
                        if !review.taskChanges.isEmpty { taskChanges(review.taskChanges) }
                        checks(review)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .onGeometryChange(for: Double.self) { $0.size.height } action: { heightAbove = $0 }
                    Group {
                        if review.files.isEmpty {
                            ContentUnavailableView("No Files Changed", systemImage: "doc")
                        } else {
                            HStack(spacing: 10) {
                                files(review)
                                changes(review)
                            }
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: max(220, space.size.height - heightAbove - 12))
                }
            }
            .scrollBounceBehavior(.basedOnSize)
        }
    }

    /// What others wrote in the task while the agent worked, which it doesn't know.
    private func taskChanges(_ lines: [AgentDiffLine]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label {
                Text("The task changed while the agent worked").font(.callout.weight(.semibold))
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                        let isGone = line.kind == .removed
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(verbatim: isGone ? "−" : "+")
                                .fontWeight(.semibold)
                                .foregroundStyle(isGone ? .red : .green)
                                .accessibilityLabel(isGone ? "Not any more" : "New")
                            Text(verbatim: line.text).fixedSize(horizontal: false, vertical: true)
                        }
                        .font(.callout)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .onGeometryChange(for: Double.self) { $0.size.height } action: { changesHeight = $0 }
            }
            .frame(height: min(changesHeight, 110))
            Text("It worked from the text before this. Accept the work as it is, or tell the agent with Ask for Changes.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .padding(12)
        .background(.orange.opacity(0.08), in: .rect(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
    }

    @ViewBuilder
    private func checks(_ review: AgentReview) -> some View {
        if review.checks.isEmpty {
            Text("This project has no checks. Add some, such as cargo test, in Project Settings.")
                .font(.caption)
                .foregroundStyle(.secondary)
        } else {
            let isRunning = isChecking || review.checks.contains { $0.state == .running }
            let wasRun = !review.checks.contains { $0.state == .waiting }
            VStack(alignment: .leading, spacing: 6) {
                if !review.changedChecks.isEmpty {
                    Label {
                        Text(verbatim: "The agent changed files the checks are made of: \(review.changedChecks.joined(separator: ", "))")
                            .lineLimit(2)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                    }
                    .font(.caption)
                }
                ScrollView {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(Array(review.checks.enumerated()), id: \.offset) { AgentCheckRow(check: $1) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 170)
                .fixedSize(horizontal: false, vertical: true)
                Button(isRunning ? "Running Checks…" : wasRun ? "Run Checks Again" : "Run Checks", action: runChecks)
                    .glassButton()
                    .controlSize(.small)
                    .disabled(isRunning || doing != nil)
            }
        }
    }

    private func files(_ review: AgentReview) -> some View {
        List(selection: $path) {
            ForEach(review.files, id: \.path) { file in
                HStack(spacing: 6) {
                    Text(verbatim: file.path).lineLimit(1).truncationMode(.head).help(file.path)
                    Spacer()
                    if file.change != .changed {
                        Text(file.change == .added ? "New" : "Deleted").foregroundStyle(.secondary)
                    }
                    if file.added > 0 { Text(verbatim: "+\(file.added)").foregroundStyle(.green) }
                    if file.removed > 0 { Text(verbatim: "−\(file.removed)").foregroundStyle(.red) }
                }
                .font(.caption)
                .tag(file.path)
            }
        }
        .listStyle(.plain)
        .frame(width: 270)
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
        .clipShape(.rect(cornerRadius: 8))
    }

    private func changes(_ review: AgentReview) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let skipped = review.files.first(where: { $0.path == path })?.skipped, !skipped.isEmpty {
                    note("\(skipped). Open the folder to look at it.")
                } else if let linesProblem {
                    note(linesProblem)
                } else if let lines, lines.isEmpty {
                    note("Only its permissions changed, or it is empty.")
                } else if let lines {
                    ForEach(Array(lines.enumerated()), id: \.offset) { AgentDiffRow(line: $1) }
                }
            }
            .padding(.vertical, 6)
        }
        // A new file starts at its top.
        .id(path)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(nsColor: .textBackgroundColor), in: .rect(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
    }

    private func note(_ text: String) -> some View {
        Text(verbatim: text).foregroundStyle(.secondary).padding(10)
    }

    // MARK: Decisions

    private var decisions: some View {
        HStack(spacing: 8) {
            Button("Discard…", role: .destructive) { isDiscarding = true }
                .disabled(review == nil || doing != nil)
            progress
            Spacer()
            Button("Close", role: .cancel) { dismiss() }
                .keyboardShortcut(.cancelAction)
            Button("Ask for Changes…") {
                prefill()
                step = .asking
                isWriting = true
            }
            .disabled(review == nil || doing != nil)
            Button("Accept") {
                guard let review else { return }
                if review.uncommitted > 0 {
                    message = review.message
                    step = .committing
                    isWriting = true
                } else {
                    accept(message: nil)
                }
            }
            .buttonStyle(.borderedProminent)
            .disabled(review == nil || doing != nil)
            .help("Moves the item to Done. The branch stays for you to push.")
        }
    }

    private var committing: some View {
        VStack(alignment: .leading, spacing: 8) {
            let count = review?.uncommitted ?? 0
            Text("\(count == 1 ? "1 file has" : "\(count) files have") changes that aren’t committed. Commit them on the branch with this message, or accept and leave them as they are.")
                .fixedSize(horizontal: false, vertical: true)
            editor($message)
            HStack(spacing: 8) {
                progress
                Spacer()
                back
                Button("Accept Without") { accept(message: nil) }.disabled(doing != nil)
                Button("Commit and Accept") { accept(message: message) }
                    .buttonStyle(.borderedProminent)
                    .disabled(doing != nil || isBlank(message))
            }
        }
    }

    private var asking: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("The agent goes on with the same session in a new terminal and reads this first. It is kept in the item’s notes too. A terminal it still has open closes.")
                .fixedSize(horizontal: false, vertical: true)
            editor($comment)
            HStack(spacing: 8) {
                progress
                Spacer()
                back
                Button("Send") {
                    let comment = comment
                    decide("Opening the agent…") { try $0.askForChanges(runId: $1, comment: comment) }
                }
                .buttonStyle(.borderedProminent)
                .disabled(doing != nil || isBlank(comment))
            }
        }
    }

    private func editor(_ text: Binding<String>) -> some View {
        TextEditor(text: text)
            .font(.body)
            .focused($isWriting)
            .padding(6)
            .frame(height: 100)
            .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(.separator) }
            .disabled(doing != nil)
    }

    private var back: some View {
        Button("Back", role: .cancel) { step = .looking }
            .keyboardShortcut(.cancelAction)
            .disabled(doing != nil)
    }

    @ViewBuilder
    private var progress: some View {
        if let doing {
            ProgressView().controlSize(.small)
            Text(doing).foregroundStyle(.secondary)
        }
    }

    private var discardMessage: String {
        let lost = switch review?.uncommitted ?? 0 {
        case 0: "Everything in it is committed."
        case 1: "Changes in 1 file aren’t committed and are lost for good."
        case let count: "Changes in \(count) files aren’t committed and are lost for good."
        }
        return "The branch’s folder is removed. \(lost) The branch \(run.branch) stays, with its commits."
    }

    /// Only while the person hasn't written anything of their own.
    private func prefill() {
        guard comment == prefilled else { return }
        prefilled = review?.changesAsComment ?? ""
        comment = prefilled
    }

    private func isBlank(_ text: String) -> Bool {
        text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func accept(message: String?) {
        decide(message == nil ? "Moving it to Done…" : "Committing…") { _ = try $0.accept(runId: $1, message: message) }
    }

    /// Runs a decision off the main thread. The sheet closes when it worked.
    private func decide(_ doing: String, _ work: @escaping @Sendable (AgentHub, String) throws -> Void) {
        guard self.doing == nil else { return }
        self.doing = doing
        problem = nil
        Task {
            do {
                try await model.agents.decide(on: run, work)
                dismiss()
            } catch {
                problem = error.userMessage
                // It may be refused because the task changed a moment ago: then this shows how.
                await readAgain()
            }
            self.doing = nil
            model.reload()
        }
    }

    // MARK: Reading

    /// Reads the review, and its checks again while they run.
    private func watch() async {
        while !Task.isCancelled {
            do {
                let found = try await model.agents.review(of: run)
                guard !Task.isCancelled else { return }
                if found != review { review = found }
                if path == nil { path = found.files.first?.path }
            } catch {
                guard !Task.isCancelled else { return }
                // After a decision there is nothing to review; what is shown stays until it closes.
                if review == nil, doing == nil { problem = error.userMessage }
                return
            }
            repeat {
                try? await Task.sleep(for: .seconds(1))
            } while !Task.isCancelled && !(isChecking || review?.checks.contains { $0.state == .running || $0.state == .waiting } == true)
        }
    }

    /// The core counts the changes of the task as seen once they were asked for, so never for a sheet that
    /// is gone.
    private func readAgain() async {
        guard model.runBeingReviewed?.id == run.id else { return }
        if let found = try? await model.agents.review(of: run) { review = found }
    }

    private func readLines() async {
        (lines, linesProblem) = (nil, nil)
        guard let path, let file = review?.files.first(where: { $0.path == path }), file.skipped.isEmpty else { return }
        do {
            let found = try await model.agents.lines(of: path, in: run)
            guard !Task.isCancelled else { return }
            lines = found
        } catch {
            guard !Task.isCancelled else { return }
            linesProblem = error.userMessage
        }
    }

    private func runChecks() {
        isChecking = true
        problem = nil
        Task {
            do { try await model.agents.runChecks(of: run, byHand: true) } catch { problem = error.userMessage }
            await readAgain()
            isChecking = false
            model.agents.reloadRuns()
        }
    }
}

private struct AgentCheckRow: View {
    let check: AgentCheck
    @ViewState private var showsOutput = false

    var body: some View {
        if check.output.isEmpty {
            label
        } else {
            DisclosureGroup(isExpanded: $showsOutput) {
                Text(verbatim: check.output)
                    .font(.caption.monospaced())
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
                    .background(Color(nsColor: .textBackgroundColor), in: .rect(cornerRadius: 6))
            } label: {
                label
            }
        }
    }

    private var label: some View {
        HStack(spacing: 8) {
            Image(systemName: check.state.symbol).foregroundStyle(check.state.color)
            Text(verbatim: check.command).font(.caption.monospaced()).lineLimit(1).help(check.command)
            Text(verbatim: check.seconds.map { "\(check.state.title) in \($0) s" } ?? check.state.title)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }
}

private struct AgentDiffRow: View {
    let line: AgentDiffLine

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: line.kind == .gap ? "⋯" : "\(line.number)")
                .foregroundStyle(.secondary)
                .frame(width: 42, alignment: .trailing)
            Text(verbatim: mark).frame(width: 8)
            Text(verbatim: line.text.isEmpty ? " " : line.text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(.caption.monospaced())
        .padding(.vertical, 1)
        .background(background)
    }

    private var mark: String {
        switch line.kind {
        case .added: "+"
        case .removed: "−"
        case .same, .gap: " "
        }
    }

    private var background: Color {
        switch line.kind {
        case .added: .green.opacity(0.18)
        case .removed: .red.opacity(0.16)
        case .same, .gap: .clear
        }
    }
}
