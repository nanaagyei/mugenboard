import AppKit
import OpenBoardCore
import SwiftUI

// MARK: Shared parts

private struct Waiting: View {
    let text: String

    var body: some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text(text).foregroundStyle(.secondary)
        }
    }
}

/// Why something failed, and the button that helps when Mugen may not use the repository.
private struct ProblemView: View {
    let problem: GitHubProblem
    let accessURL: String

    var body: some View {
        HStack(spacing: 12) {
            Label {
                Text(problem.message).fixedSize(horizontal: false, vertical: true)
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
            }
            if problem.needsAccess {
                Spacer(minLength: 0)
                AccessButton(title: "Give Access…", address: accessURL)
            }
        }
    }
}

/// What a whole sheet has to say, in the middle of it: nothing there, or why it failed.
private struct CenteredNotice<Actions: View>: View {
    let symbol: String
    var tint: Color = .secondary
    let title: String
    let text: String
    @ViewBuilder let actions: Actions

    var body: some View {
        VStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.system(size: 34))
                .foregroundStyle(tint)
                .accessibilityHidden(true)
            Text(title).font(.title3.weight(.semibold))
            Text(verbatim: text)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            HStack { actions }.padding(.top, 4)
        }
        .frame(maxWidth: 420)
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Opens the page on GitHub where a person chooses which repositories Mugen may use.
private struct AccessButton: View {
    var title = "Choose Repositories on GitHub…"
    let address: String

    var body: some View {
        Button(title) {
            if let url = URL(string: address) { NSWorkspace.shared.open(url) }
        }
        .help("Choose on GitHub which repositories Mugen may use")
    }
}

/// What to do when a repository isn't in the list.
private struct MissingRepository: View {
    let gitHub: GitHubModel
    @ViewState private var hasCopied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Is one missing? Choose it on GitHub if it’s yours. If it’s someone else’s, its owner has to install Mugen’s GitHub app, or you use gh’s sign-in, which sees all you can open.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                AccessButton(address: gitHub.hub.accessUrl())
                Button(hasCopied ? "Copied" : "Copy Link for the Owner") {
                    copyToPasteboard(gitHub.hub.accessUrl())
                    hasCopied = true
                }
                Button("Use gh’s Sign-In") { gitHub.connectWithGh() }
            }
            .controlSize(.small)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Connecting GitHub, step by step. Settings and the project's GitHub sheet show the same one, and
/// each stops waiting for the code when it closes.
struct GitHubSignInView: View {
    let gitHub: GitHubModel
    @ViewState private var hasCopied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            switch gitHub.signIn {
            case nil:
                start
            case .asking:
                Waiting(text: "Asking GitHub for a code…")
            case .usingGh:
                Waiting(text: "Asking the GitHub command…")
            case .waiting(let code):
                enter(code)
            case .failed(let problem):
                ProblemView(problem: problem, accessURL: gitHub.hub.accessUrl())
                HStack {
                    Button("Get a New Code") { gitHub.connect() }
                    ghButton
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var start: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Import issues, keep them the same as your work items, and see each item’s pull request. Mugen sees only the repositories you choose.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Text("Working in someone else’s repository? gh’s sign-in sees every repository you can open. Mugen’s own sees those whose owner installed its GitHub app.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Button("Connect GitHub…") { gitHub.connect() }
                ghButton
            }
        }
    }

    private var ghButton: some View {
        Button("Use gh’s Sign-In") { gitHub.connectWithGh() }
            .help("Use the GitHub command’s sign-in on this Mac")
    }

    private func enter(_ code: GitHubCode) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Enter this code on GitHub to connect it to Mugen.")
            Text(verbatim: code.code)
                .font(.system(size: 28, weight: .semibold, design: .monospaced))
                .textSelection(.enabled)
                .fixedSize()
                .accessibilityLabel("Code \(code.code)")
            HStack {
                Button("Open GitHub") {
                    if let url = URL(string: code.url) { NSWorkspace.shared.open(url) }
                }
                Button(hasCopied ? "Copied" : "Copy Code") {
                    copyToPasteboard(code.code)
                    hasCopied = true
                }
                Spacer()
                Button("Cancel") { gitHub.cancelSignIn() }
            }
            Waiting(text: "Waiting for you to enter it…")
        }
        .onChange(of: code.code) { hasCopied = false }
    }
}

// MARK: Settings

/// Settings › GitHub: the sign-in, and which projects are linked.
struct GitHubSettings: View {
    let model: AppModel?
    @ViewState private var isDisconnecting = false

    var body: some View {
        Form {
            if let model {
                Section(SettingEntry.gitHubAccount.title) {
                    account(model.gitHub)
                        .settingAnchor(.gitHubAccount)
                }
                Section {
                    projects(model)
                        .settingAnchor(.gitHubProjects)
                } header: {
                    Text(SettingEntry.gitHubProjects.title)
                } footer: {
                    Text("Choose a project’s repository in its Project Settings. Linked projects sync about once a minute while Mugen is open.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            } else {
                Text("Your data could not be opened.")
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .task { await model?.gitHub.loadAccount() }
        .onDisappear { model?.gitHub.cancelSignIn() }
        .confirmationDialog("Disconnect GitHub?", isPresented: $isDisconnecting) {
            Button("Disconnect", role: .destructive) {
                Task { await model?.gitHub.disconnect() }
            }
        } message: {
            Text("Linked projects stop syncing until you connect again. Nothing is deleted, here or on GitHub.")
        }
    }

    @ViewBuilder
    private func account(_ gitHub: GitHubModel) -> some View {
        if gitHub.signIn != nil {
            GitHubSignInView(gitHub: gitHub)
        } else {
            switch gitHub.account {
            case .unknown:
                Waiting(text: "Checking…")
            case .signedOut:
                GitHubSignInView(gitHub: gitHub)
            case .signedIn(let account):
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Signed in as \(account.login)")
                        if account.usesGh {
                            Text("With the GitHub command’s sign-in")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                    Spacer()
                    if !account.usesGh { AccessButton(address: gitHub.hub.accessUrl()) }
                    Button("Disconnect…") { isDisconnecting = true }
                }
            case .failed(let problem):
                VStack(alignment: .leading, spacing: 10) {
                    ProblemView(problem: problem, accessURL: gitHub.hub.accessUrl())
                    Button("Try Again") { Task { await gitHub.loadAccount() } }
                }
            }
        }
    }

    private func projects(_ model: AppModel) -> some View {
        let linked = model.projects.filter { model.gitHub.links[$0.id] != nil }
        return VStack(alignment: .leading, spacing: 10) {
            if linked.isEmpty {
                Text("No project is linked to a repository yet.")
                    .foregroundStyle(.secondary)
            }
            ForEach(linked, id: \.id) { project in
                if let link = model.gitHub.links[project.id] {
                    HStack(spacing: 8) {
                        ProjectTile(icon: project.icon, size: 20)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(project.name)
                            if let problem = link.problem {
                                Text(problem.message)
                                    .font(.caption)
                                    .foregroundStyle(.orange)
                            }
                        }
                        Spacer()
                        Text(verbatim: link.repository)
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                    }
                }
            }
        }
    }
}

/// The GitHub part of Project Settings: the linked repository, how its sync is doing, and what can be
/// done with it. `showSheet` saves the sheet and opens the project's GitHub sheet over it.
struct ProjectGitHubSection: View {
    let model: AppModel
    let project: Project
    /// Passed whether to sign in again, and whether to add every open issue.
    let showSheet: (_ connectingAgain: Bool, _ addingAll: Bool) -> Void
    @ViewState private var isUnlinking = false
    @ViewState private var isSendingAll = false
    @ViewState private var told: [String] = []

    var body: some View {
        Section("GitHub") {
            if let link = model.gitHub.links[project.id] {
                LabeledContent("Repository") {
                    HStack(spacing: 6) {
                        Text(verbatim: link.repository).textSelection(.enabled)
                        Button {
                            if let url = URL(string: "https://github.com/\(link.repository)") { NSWorkspace.shared.open(url) }
                        } label: {
                            Image(systemName: "arrow.up.right.square")
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(.secondary)
                        .help("Open on GitHub")
                        .accessibilityLabel("Open on GitHub")
                    }
                }
                status(link)
                Toggle("Add new issues by themselves", isOn: Binding(
                    get: { link.addsNew },
                    // The sheet says first how many would come.
                    set: { if $0 { showSheet(false, true) } else { model.setAddsNewIssues(false, in: project) } }
                ))
                .disabled(isSyncing)
                Toggle("Send edited titles and notes to GitHub", isOn: Binding(
                    get: { link.sendsAll },
                    set: { if $0 { isSendingAll = true } else { model.setSendsAllWords(false, in: project) } }
                ))
                .help("Status, labels, and whether you have an issue are always sent")
                .disabled(isSyncing)
                .confirmationDialog("Send edited titles and notes to GitHub?", isPresented: $isSendingAll) {
                    Button("Send") { model.setSendsAllWords(true, in: project) }
                } message: {
                    Text("Titles and notes you edited here replace those of the issues with the next sync. Everyone who can see the issues will see them.")
                }
                HStack {
                    Button("Unlink…") { isUnlinking = true }
                        .confirmationDialog("Unlink this repository?", isPresented: $isUnlinking) {
                            Button("Unlink", role: .destructive) { model.unlinkGitHub(project) }
                        } message: {
                            Text("Work items and issues stop following each other. Nothing is deleted, here or on GitHub.")
                        }
                    Spacer()
                    Button("Import Issues…") { showSheet(false, false) }
                    Button("Sync Now", action: sync)
                }
                .disabled(isSyncing)
            } else {
                Text("Link this project to a repository to import its issues and keep both sides the same.")
                    .foregroundStyle(.secondary)
                HStack {
                    Spacer()
                    Button("Choose Repository…") { showSheet(false, false) }
                }
            }
        }
    }

    private var isSyncing: Bool {
        model.gitHub.busy.contains(project.id)
    }

    @ViewBuilder
    private func status(_ link: GitHubLink) -> some View {
        if isSyncing {
            Waiting(text: "Syncing with GitHub…")
        } else if let problem = link.problem {
            ProblemView(problem: problem, accessURL: model.gitHub.hub.accessUrl())
            if problem.needsSignIn {
                Button("Connect Again…") { showSheet(true, false) }
            }
        } else if !told.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(told, id: \.self) { Text($0) }
            }
            .foregroundStyle(.secondary)
        } else {
            // The time of the last sync isn't in the store, so nothing else redraws this.
            TimelineView(.periodic(from: .now, by: 5)) { _ in
                Text(lastSync).foregroundStyle(.secondary)
            }
        }
    }

    private var lastSync: String {
        guard let checked = model.connectorHub.githubChecked() else {
            return "Syncs about once a minute while Mugen is open."
        }
        let time = Date(timeIntervalSince1970: Double(checked) / 1000).formatted(date: .omitted, time: .shortened)
        return "Up to date. Last sync \(time)."
    }

    private func sync() {
        Task { told = await model.syncGitHub(project) ?? [] }
    }
}

// MARK: Repository and import

/// A project's way to GitHub: connect, choose a repository, and pick the issues to import. It opens at
/// the first of these that isn't done.
struct GitHubSheet: View {
    let model: AppModel
    /// Nothing until a repository is chosen, when the sheet is to make a project of it.
    @ViewState private var project: Project?
    @ViewState private var query = ""
    @ViewState private var picked: String?
    @ViewState private var choice = IssueChoice()
    /// Every open issue, and new ones by themselves, instead of some chosen by hand.
    @ViewState private var addsAll = false
    /// What is running, for the line beside the buttons.
    @ViewState private var working: String?
    @ViewState private var problem: GitHubProblem?
    @Environment(\.dismiss) private var dismiss

    init(model: AppModel, project: Project?) {
        self.model = model
        _project = State(initialValue: project)
    }

    private enum Stage { case signIn, repository, issues }

    private var gitHub: GitHubModel { model.gitHub }
    private var link: GitHubLink? { project.flatMap { gitHub.links[$0.id] } }

    private var stage: Stage {
        if gitHub.signIn != nil || !gitHub.isSignedIn { return .signIn }
        return link == nil ? .repository : .issues
    }

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(verbatim: subtitle)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(16)
            if let problem {
                ProblemView(problem: problem, accessURL: gitHub.hub.accessUrl())
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 12)
            }
            Divider()
            content
                .frame(maxWidth: .infinity, maxHeight: stage == .signIn ? nil : .infinity)
                .disabled(working != nil)
            Divider()
            footer.padding(16)
        }
        // Signing in is a few lines, so its sheet is only as tall as they are.
        .frame(width: 540, height: stage == .signIn ? nil : 540)
        .onAppear { addsAll = model.addsAllIssues }
        .task { await gitHub.loadAccount() }
        .task(id: stage) { await load() }
        .onDisappear { gitHub.cancelSignIn() }
    }

    private var subtitle: String {
        guard let project else { return "Mugen makes a project of it, with its issues as work items." }
        return link.map { "\(project.name) · \($0.repository)" } ?? project.name
    }

    private var title: String {
        switch stage {
        case .signIn: "Connect GitHub"
        case .repository: "Choose a Repository"
        case .issues: "Import Issues"
        }
    }

    private func load() async {
        problem = nil
        switch stage {
        case .signIn: break
        case .repository: await gitHub.loadRepositories()
        case .issues:
            choice = IssueChoice()
            if let project { await gitHub.loadPreview(projectID: project.id) }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch stage {
        case .signIn:
            Group {
                if case .failed(let problem) = gitHub.account, gitHub.signIn == nil {
                    failure("Couldn’t Check the Sign-In", problem) { await gitHub.loadAccount() }
                } else if case .unknown = gitHub.account, gitHub.signIn == nil {
                    Waiting(text: "Checking…")
                } else {
                    GitHubSignInView(gitHub: gitHub)
                }
            }
            .padding(20)
        case .repository:
            switch gitHub.repositories {
            case .idle, .loading: Waiting(text: "Loading your repositories…")
            case .failed(let problem): failure("Couldn’t Load Your Repositories", problem) { await gitHub.loadRepositories() }
            case .loaded(let found): repositories(found)
            }
        case .issues:
            switch gitHub.preview {
            case .idle, .loading: Waiting(text: "Loading the open issues…")
            case .failed(let problem): failure("Couldn’t Load the Issues", problem) {
                if let project { await gitHub.loadPreview(projectID: project.id) }
            }
            case .loaded(let preview): issues(preview)
            }
        }
    }

    private func failure(
        _ title: String, _ problem: GitHubProblem, again: @escaping () async -> Void
    ) -> some View {
        CenteredNotice(symbol: "exclamationmark.triangle.fill", tint: .orange, title: title, text: problem.message) {
            if problem.needsAccess { AccessButton(address: gitHub.hub.accessUrl()) }
            if problem.needsSignIn {
                Button("Connect Again…") { gitHub.connect() }
            } else {
                Button("Try Again") { Task { await again() } }
            }
        }
    }

    // MARK: Choosing a repository

    @ViewBuilder
    private func repositories(_ all: [GitHubRepository]) -> some View {
        if all.isEmpty {
            CenteredNotice(
                symbol: "tray", title: "No Repositories Yet",
                text: "On GitHub, choose which repositories Mugen may use. It sees only the ones you pick. Then check again."
            ) {
                AccessButton(address: gitHub.hub.accessUrl())
                Button("Check Again") { Task { await gitHub.loadRepositories() } }
            }
        } else {
            let words = query.trimmingCharacters(in: .whitespaces)
            let found = words.isEmpty ? all : all.filter { $0.name.localizedCaseInsensitiveContains(words) }
            VStack(spacing: 0) {
                TextField("Search repositories", text: $query)
                    .textFieldStyle(.roundedBorder)
                    .padding(12)
                List(found, id: \.name, selection: $picked) { repository in
                    HStack {
                        Text(verbatim: repository.name)
                        Spacer()
                        if repository.isPrivate {
                            Label("Private", systemImage: "lock.fill")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                .overlay {
                    if found.isEmpty { ContentUnavailableView.search(text: words) }
                }
                if !usesGh { MissingRepository(gitHub: gitHub).padding(12) }
            }
            // A search that hides the picked repository unpicks it: Link always acts on a row in view.
            .onChange(of: query) {
                if !found.contains(where: { $0.name == picked }) { picked = nil }
            }
        }
    }

    /// gh's sign-in has no list of chosen repositories: there is nothing to add to it.
    private var usesGh: Bool {
        if case .signedIn(let account) = gitHub.account { account.usesGh } else { false }
    }

    private func linkPicked() {
        guard let picked else { return }
        let hub = gitHub.hub, known = project?.id
        run(known == nil ? "Adding \(picked)…" : "Linking \(picked)…") {
            guard let known else { return try hub.addProject(repository: picked) }
            try hub.link(projectId: known, repository: picked)
            return known
        } done: { id in
            // Everything is the usual choice for a repository that was just linked; the next step says how many.
            addsAll = true
            model.reload()
            guard known == nil else { return }
            project = model.project(withID: id)
            // Whoever stops here finds the new board open.
            model.destination = .project(id)
            model.projectTab = .workItems
        }
    }

    // MARK: Choosing issues

    /// Once new issues come by themselves, there is only choosing left.
    private var isAddingAll: Bool { addsAll && link?.addsNew != true }

    private func issues(_ preview: GitHubPreview) -> some View {
        VStack(spacing: 0) {
            if link?.addsNew != true {
                VStack(alignment: .leading, spacing: 6) {
                    Toggle("Add every open issue, and new ones as they’re opened", isOn: $addsAll)
                        .toggleStyle(.checkbox)
                    Text("Moving a work item to Done closes its issue for everyone. Deleting one here leaves the issue, and it doesn’t come back.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
            }
            if isAddingAll { Spacer(minLength: 0) } else { someIssues(preview) }
        }
    }

    /// Turns the switch on, then syncs once, which brings the issues in.
    private func addAll() {
        guard let id = project?.id else { return }
        let hub = gitHub.hub
        run("Adding the open issues…") {
            try hub.setAddsNew(projectId: id, on: true)
            _ = try hub.syncNow(projectId: id)
        } done: { _ in
            showBoard()
        }
    }

    private func showBoard() {
        dismiss()
        if let project { model.destination = .project(project.id) }
        model.projectTab = .workItems
        model.reload()
    }

    @ViewBuilder
    private func someIssues(_ preview: GitHubPreview) -> some View {
        if preview.issues.isEmpty {
            CenteredNotice(
                symbol: "checkmark.circle", title: "Nothing to Import",
                text: preview.alreadyLinked > 0
                    ? "Every open issue of \(preview.repository) is on a board already."
                    : "\(preview.repository) has no open issues."
            ) {
                EmptyView()
            }
        } else {
            let shown = choice.shown(preview.issues)
            let labels = IssueChoice.labels(of: preview.issues)
            let allTicked = choice.chosen(preview.issues).count == shown.count
            VStack(spacing: 0) {
                HStack {
                    Button(allTicked ? "Untick All" : "Tick All") { choice.setAll(!allTicked, of: preview.issues) }
                    Spacer()
                    if !labels.isEmpty {
                        Picker("Label", selection: $choice.label) {
                            Text("Every label").tag(String?.none)
                            ForEach(labels, id: \.self) { Text(verbatim: $0).tag(Optional($0)) }
                        }
                        .fixedSize()
                        .help("Show only issues with this label")
                    }
                }
                .padding(12)
                List(shown, id: \.number) { issue in
                    Toggle(isOn: ticked(issue)) {
                        HStack(spacing: 8) {
                            Text(verbatim: "#\(issue.number)")
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                            Text(verbatim: issue.title)
                                .lineLimit(1)
                                .help(issue.title)
                            Spacer(minLength: 8)
                            if !issue.people.isEmpty {
                                Text(verbatim: GitHubTask.names(issue.people))
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                                    .help("Who has it on GitHub")
                            }
                            Text(verbatim: issue.labels.joined(separator: ", "))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                                .frame(maxWidth: 140, alignment: .trailing)
                        }
                    }
                    .toggleStyle(.checkbox)
                }
                if preview.alreadyLinked > 0 {
                    Text("Not listed because they are on a board already: \(preview.alreadyLinked)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(12)
                }
            }
        }
    }

    private func ticked(_ issue: GitHubIssue) -> Binding<Bool> {
        Binding(
            get: { !choice.skipped.contains(issue.number) },
            set: { if $0 { choice.skipped.remove(issue.number) } else { choice.skipped.insert(issue.number) } }
        )
    }

    private func importIssues(_ numbers: [Int64]) {
        guard let id = project?.id else { return }
        let hub = gitHub.hub
        run("Importing \(IssueChoice.count(numbers.count))…") {
            _ = try hub.importIssues(projectId: id, numbers: numbers)
        } done: { _ in
            showBoard()
        }
    }

    // MARK: Buttons

    private var footer: some View {
        HStack {
            if let working { Waiting(text: working) }
            Spacer()
            Button(stage == .signIn ? "Close" : "Cancel", role: .cancel) { dismiss() }
                .keyboardShortcut(.cancelAction)
            switch stage {
            case .signIn:
                EmptyView()
            case .repository:
                Button(project == nil ? "Add Project" : "Link Repository", action: linkPicked)
                    .keyboardShortcut(.defaultAction)
                    .disabled(picked == nil || working != nil)
            case .issues:
                if case .loaded(let preview) = gitHub.preview, isAddingAll {
                    Button(preview.issues.isEmpty ? "Add New Issues" : "Add All \(IssueChoice.count(preview.issues.count))", action: addAll)
                        .keyboardShortcut(.defaultAction)
                        .disabled(working != nil)
                } else if case .loaded(let preview) = gitHub.preview, !preview.issues.isEmpty {
                    let numbers = choice.chosen(preview.issues).map(\.number)
                    Button("Import \(IssueChoice.count(numbers.count))") { importIssues(numbers) }
                        .keyboardShortcut(.defaultAction)
                        .disabled(numbers.isEmpty || working != nil)
                }
            }
        }
    }

    private func run<Answer: Sendable>(
        _ text: String, _ work: @escaping @Sendable () throws -> Answer, done: @escaping (Answer) -> Void
    ) {
        working = text
        problem = nil
        Task {
            do {
                done(try await offMain(work))
            } catch {
                problem = GitHubModel.problem(error)
            }
            working = nil
        }
    }
}

// MARK: Start Work

/// Asks for the branch's name, then makes it in a folder of its own.
struct StartWorkSheet: View {
    let model: AppModel
    let task: TaskItem
    @ViewState private var branch = ""
    @ViewState private var isOffline = false
    @ViewState private var isWorking = false
    @ViewState private var problem: GitHubProblem?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Start Work on \(model.identifier(of: task))").font(.headline)
            Text("Makes a branch in a folder of its own, beside the project’s folder, and moves the work item to In Progress. What you have open now stays as it is.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            LabeledContent("Branch") {
                TextField("Branch", text: $branch)
                    .labelsHidden()
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospaced())
            }
            .disabled(isWorking)
            Toggle("Start from what is already here, without fetching", isOn: $isOffline)
                .help("For when you’re offline. The branch may miss the newest commits.")
                .disabled(isWorking)
            if let problem { ProblemView(problem: problem, accessURL: model.gitHub.hub.accessUrl()) }
            HStack {
                if isWorking {
                    Waiting(text: isOffline ? "Making the branch…" : "Getting the newest commits…")
                }
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Start Work", action: start)
                    .keyboardShortcut(.defaultAction)
                    .disabled(isWorking || branch.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(20)
        .frame(width: 480)
        .onAppear {
            do {
                branch = try model.gitHub.hub.suggestedBranch(taskId: task.id)
            } catch {
                problem = GitHubModel.problem(error)
            }
        }
    }

    private func start() {
        let hub = model.gitHub.hub, id = task.id, offline = isOffline
        let name = branch.trimmingCharacters(in: .whitespaces)
        isWorking = true
        problem = nil
        Task {
            do {
                _ = try await offMain { try hub.startWork(taskId: id, branch: name, offline: offline) }
                model.reload()
                dismiss()
            } catch {
                problem = GitHubModel.problem(error)
            }
            isWorking = false
        }
    }
}

// MARK: On a work item

/// The issue, pull request, and branch of a task, and starting an agent on it, in the task panel. Projects that use neither GitHub
/// nor Git don't see it.
struct TaskGitHubSection: View {
    let model: AppModel
    let task: TaskItem

    private var found: GitHubTask? { model.gitHub.tasks[task.id] }
    private var isLinked: Bool { model.gitHub.links[task.projectId] != nil }
    private var hasProjectFolder: Bool { model.gitHub.projectsWithFolder.contains(task.projectId) }
    private var issue: String { found?.issue ?? "" }
    private var branch: String { found?.branch ?? "" }

    private var showsPeople: Bool {
        guard let found, !issue.isEmpty else { return false }
        return !found.people.isEmpty || isHeld || found.hasOwnWords
    }

    /// The person took the item here, and isn't on its issue.
    private var isHeld: Bool { found?.isHeld == true && task.assigneeId != nil }

    private var showsIssue: Bool { !issue.isEmpty || isLinked }
    private var showsBranch: Bool { !branch.isEmpty || (task.status != .done && (isLinked || hasProjectFolder)) }

    var body: some View {
        let showsAgent = model.canStartAgent(task)
        if showsIssue || found?.pull != nil || showsBranch || showsAgent {
            GlassGroup {
                VStack(spacing: 0) {
                    if showsIssue {
                        PropertyRow("Issue", symbol: "smallcircle.filled.circle",
                                    isLast: !showsPeople && found?.pull == nil && !showsBranch && !showsAgent) { issueControl }
                    }
                    if let found, showsPeople { people(found) }
                    if let pull = found?.pull {
                        PropertyRow("Pull request", symbol: "arrow.triangle.pull", isLast: !showsBranch && !showsAgent) { pullControl(pull) }
                    }
                    if showsBranch {
                        PropertyRow("Branch", symbol: "arrow.triangle.branch", isLast: !showsAgent) { branchControl }
                    }
                    if showsAgent {
                        PropertyRow("Agent", symbol: "sparkles", isLast: true) {
                            Button("Start with Agent…") { model.taskStartingAgent = task }
                                .glassButton()
                                .controlSize(.small)
                                .help("Read what an agent would be told, then start it in your terminal")
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var issueControl: some View {
        if issue.isEmpty {
            let isCreating = model.gitHub.busy.contains(task.id)
            Button(isCreating ? "Creating…" : "Create GitHub Issue…") { model.taskBecomingIssue = task }
                .glassButton()
                .controlSize(.small)
                .disabled(isCreating)
        } else {
            HStack(spacing: 6) {
                if found?.isDisconnected == true {
                    Text("Out of reach")
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .help("The issue was deleted or moved, or Mugen may no longer use its repository.")
                }
                page(issue, found?.issueUrl ?? "")
            }
        }
    }

    /// Who has the issue on GitHub, and what differs between it and the item here.
    @ViewBuilder
    private func people(_ found: GitHubTask) -> some View {
        let names = GitHubTask.names(found.people)
        if !found.people.isEmpty {
            PropertyRow("On GitHub", symbol: "person") {
                Text(verbatim: names)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: 190, alignment: .trailing)
                    .help(names)
            }
        }
        if isHeld {
            HStack(spacing: 8) {
                note(found.people.isEmpty ? "You’re not on the issue on GitHub. That needs write access to the repository."
                    : "You’re not on the issue on GitHub, because \(names) took it first.")
                if !found.people.isEmpty {
                    Button("Join") { model.take(task, join: true) }
                        .glassButton()
                        .controlSize(.small)
                }
            }
            .padding(12)
        }
        if found.hasOwnWords {
            VStack(alignment: .leading, spacing: 8) {
                note("Your title or notes differ from the issue’s. They stay here.")
                HStack {
                    Button("Send to GitHub…") { model.taskSendingWords = task }
                    Button("Use GitHub’s") { model.settleWords(of: task, send: false) }
                }
                .glassButton()
                .controlSize(.small)
                .disabled(model.gitHub.busy.contains(task.id))
            }
            .padding(12)
        }
    }

    private func note(_ text: String) -> some View {
        Text(verbatim: text)
            .font(.caption)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func pullControl(_ pull: GitHubPull) -> some View {
        HStack(spacing: 6) {
            Image(systemName: pull.state.symbol).foregroundStyle(pull.state.color)
            Text(pull.state.title).font(.caption)
            page("#\(pull.number)", pull.url)
        }
    }

    @ViewBuilder
    private var branchControl: some View {
        if branch.isEmpty {
            startButton
                .disabled(!hasProjectFolder)
                .help(hasProjectFolder ? "Make a branch in a folder of its own"
                    : "Start Work needs a local folder. Choose one in Project Settings.")
        } else {
            HStack(spacing: 6) {
                Text(verbatim: branch)
                    .font(.caption.monospaced())
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .frame(maxWidth: 150, alignment: .trailing)
                    .help(branch)
                Button { copyToPasteboard(branch) } label: { Image(systemName: "document.on.document") }
                    .glassButton(circle: true)
                    .controlSize(.small)
                    .help("Copy the branch’s name")
                    .accessibilityLabel("Copy the branch’s name")
                if let folder = found?.folder, found?.hasFolder == true {
                    Button { NSWorkspace.shared.open(URL(fileURLWithPath: folder)) } label: { Image(systemName: "folder") }
                        .glassButton(circle: true)
                        .controlSize(.small)
                        .help("Open its folder, \(folder)")
                        .accessibilityLabel("Open its folder")
                } else if task.status != .done {
                    startButton.help("Its folder is gone. Make it again from the branch.")
                }
            }
        }
    }

    private var startButton: some View {
        Button("Start Work…") { model.taskStartingWork = task }
            .glassButton()
            .controlSize(.small)
    }

    private func page(_ text: String, _ address: String) -> some View {
        Button { if let url = WebLink.url(address) { NSWorkspace.shared.open(url) } } label: {
            Label { Text(verbatim: text) } icon: { Image(systemName: "arrow.up.right.square") }
        }
        .glassButton()
        .controlSize(.small)
        .disabled(address.isEmpty)
        .help(address)
        .contextMenu {
            Button("Copy Link") { copyToPasteboard(address) }
        }
    }
}

/// `#24 · Approved` on a card or row.
struct GitHubChip: View {
    let item: GitHubTask

    var body: some View {
        if let text = item.chip {
            Chip {
                Image(systemName: item.pull?.state.symbol ?? "smallcircle.filled.circle")
                    .foregroundStyle(item.pull?.state.color ?? .secondary)
                Text(verbatim: text).lineLimit(1).foregroundStyle(.secondary)
            }
            .help(item.pull?.title ?? "GitHub issue \(item.issue)")
            .accessibilityLabel("GitHub \(text)")
        }
    }
}

/// `@kofi` on a card or row: who has the issue on GitHub.
struct GitHubPeopleChip: View {
    let item: GitHubTask
    let showsMe: Bool

    var body: some View {
        if let text = item.peopleChip(showsMe: showsMe) {
            Chip {
                Image(systemName: "person").foregroundStyle(.secondary)
                Text(verbatim: text).lineLimit(1).foregroundStyle(.secondary)
            }
            .help("On GitHub: \(GitHubTask.names(item.people))")
            .accessibilityLabel("On GitHub: \(GitHubTask.names(item.people))")
        }
    }
}

/// Beside the board's title while the project's sync fails.
struct GitHubNotSyncingButton: View {
    let model: AppModel
    let project: Project

    var body: some View {
        if let problem = model.gitHub.links[project.id]?.problem {
            Button { model.projectBeingEdited = project } label: {
                Label {
                    Text("GitHub isn’t syncing")
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                }
            }
            .glassButton()
            .controlSize(.small)
            .fixedSize()
            .help(problem.message)
        }
    }
}

// MARK: Over the window

private struct GitHubSheetProject: Identifiable {
    let project: Project
    var id: String { project.id }
}

private struct ReviewedRun: Identifiable {
    let run: AgentRun
    var id: String { run.id }
}

private struct StartingTask: Identifiable {
    let task: TaskItem
    var id: String { task.id }
}

/// The sheets and questions of GitHub over the window.
struct GitHubPrompts: ViewModifier {
    let model: AppModel

    func body(content: Content) -> some View {
        content
            .sheet(item: Binding(
                get: { model.gitHubProject.map(GitHubSheetProject.init) },
                set: { model.gitHubProject = $0?.project }
            )) { shown in
                GitHubSheet(model: model, project: shown.project)
            }
            .sheet(isPresented: Bindable(model).isAddingFromGitHub) {
                GitHubSheet(model: model, project: nil)
            }
            .sheet(item: Binding(
                get: { model.taskStartingWork.map(StartingTask.init) },
                set: { model.taskStartingWork = $0?.task }
            )) { shown in
                StartWorkSheet(model: model, task: shown.task)
            }
            .sheet(item: Binding(
                get: { model.taskStartingAgent.map(StartingTask.init) },
                set: { model.taskStartingAgent = $0?.task }
            )) { shown in
                StartAgentSheet(model: model, task: shown.task)
            }
            .sheet(item: Binding(
                get: { model.runBeingReviewed.map(ReviewedRun.init) },
                set: { model.runBeingReviewed = $0?.run }
            )) { shown in
                AgentReviewSheet(model: model, run: shown.run)
            }
            .confirmationDialog(
                "Create an issue on GitHub?",
                isPresented: isPresent(model, \.taskBecomingIssue),
                presenting: model.taskBecomingIssue
            ) { task in
                Button("Create Issue") { model.createGitHubIssue(for: task) }
            } message: { task in
                Text(verbatim: "Its title, notes, and labels go to \(model.gitHub.links[task.projectId]?.repository ?? "GitHub"), and both sides stay the same from then on.")
            }
            .confirmationDialog(
                model.joining?.title ?? "", isPresented: isPresent(model, \.joining), presenting: model.joining
            ) { question in
                Button("Join") { model.take(question.task, join: true) }
            } message: { _ in
                Text("On GitHub you’ll be assigned to it together.")
            }
            .confirmationDialog(
                "Replace the issue’s title and description?",
                isPresented: isPresent(model, \.taskSendingWords), presenting: model.taskSendingWords
            ) { task in
                Button("Send") { model.settleWords(of: task, send: true) }
            } message: { _ in
                Text("Everyone who can see the issue will see them.")
            }
            .alert("GitHub", isPresented: isPresent(model, \.gitHubNotice), presenting: model.gitHubNotice) { _ in
                Button("OK") {}
            } message: { message in
                Text(verbatim: message)
            }
    }
}
