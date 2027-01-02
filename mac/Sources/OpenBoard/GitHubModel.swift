import Foundation
import OpenBoardCore
import SwiftUI

/// Runs a call that reaches GitHub or runs Git away from the main thread.
nonisolated func offMain<Value: Sendable>(_ work: @escaping @Sendable () throws -> Value) async throws -> Value {
    try await Task.detached { try work() }.value
}

/// Something asked of GitHub, for a view that shows each step of it.
enum Loading<Value> {
    case idle, loading
    case loaded(Value)
    case failed(GitHubProblem)
}

/// GitHub as the window shows it: who is signed in, which projects are linked, and what each task has
/// there. The rules live in the core (`GitHubHub`), whose slow calls open a store of their own.
/// What a person can do with it is in `AppModel+GitHub.swift`.
@Observable
final class GitHubModel {
    enum Account {
        case unknown, signedOut
        case signedIn(GitHubAccount)
        case failed(GitHubProblem)
    }

    /// Signing in, from asking for a code until it was entered on GitHub.
    enum SignIn {
        case asking, usingGh
        case waiting(GitHubCode)
        case failed(GitHubProblem)
    }

    let hub: GitHubHub
    private(set) var account: Account = .unknown
    private(set) var signIn: SignIn?
    private(set) var repositories: Loading<[GitHubRepository]> = .idle
    /// The open issues of the project whose sheet is open.
    private(set) var preview: Loading<GitHubPreview> = .idle

    /// By project, for projects linked to a repository.
    private(set) var links: [String: GitHubLink] = [:]
    /// By task, for tasks with an issue, a pull request, or a branch.
    private(set) var tasks: [String: GitHubTask] = [:]
    /// Projects with a local folder, which Start Work needs.
    private(set) var projectsWithFolder: Set<String> = []
    /// Projects being synced and tasks an issue is being made for.
    var busy: Set<String> = []

    @ObservationIgnored private var signInTask: Task<Void, Never>?
    /// Counts the loads, so an answer that comes after a newer question is dropped.
    @ObservationIgnored private var repositoriesAsked = 0
    @ObservationIgnored private var previewsAsked = 0

    init(store: ProjectStore, storePath: String) {
        hub = GitHubHub(store: store, storePath: storePath)
    }

    static func problem(_ error: Error) -> GitHubProblem {
        explainGithubProblem(message: error.userMessage)
    }

    var isSignedIn: Bool {
        if case .signedIn = account { true } else { false }
    }

    /// Reads what the store knows about GitHub. `shown` are the projects whose tasks are on screen.
    func reload(projects: [String], shown: [String], store: ProjectStore) {
        if isPretending { return }
        var links: [String: GitHubLink] = [:]
        var folders: Set<String> = []
        for id in projects {
            links[id] = (try? hub.repositoryLink(projectId: id)) ?? nil
            let folder = (try? store.projectRepository(projectId: id)) ?? nil
            if folder?.isEmpty == false { folders.insert(id) }
        }
        let tasks = (try? hub.tasks(projectIds: shown)) ?? [:]
        // Set only what changed: cards read these.
        if links != self.links { self.links = links }
        if tasks != self.tasks { self.tasks = tasks }
        if folders != projectsWithFolder { projectsWithFolder = folders }
    }

    // MARK: Signing in

    /// Reads who is signed in. Only screens that show it ask: it opens the Keychain.
    func loadAccount() async {
        if isPretending { return }
        let hub = hub
        do {
            let found = try await offMain { try hub.account() }
            account = found.map { Account.signedIn($0) } ?? .signedOut
        } catch {
            account = .failed(Self.problem(error))
        }
    }

    /// Asks for a code, shows it, and waits until it was entered on GitHub.
    func connect() {
        signInTask?.cancel()
        signIn = .asking
        let hub = hub
        signInTask = Task {
            do {
                let code = try await offMain { try hub.beginSignIn() }
                try Task.checkCancellation()
                signIn = .waiting(code)
                let end = Date.now.addingTimeInterval(TimeInterval(code.expiresIn))
                var wait: UInt64? = code.interval
                while let seconds = wait {
                    try await Task.sleep(for: .seconds(Int(seconds)))
                    guard Date.now < end else {
                        signIn = .failed(GitHubProblem(
                            message: "The code expired before it was entered.", needsAccess: false, needsSignIn: true))
                        return
                    }
                    wait = try await offMain { try hub.pollSignIn() }
                    try Task.checkCancellation()
                }
                await loadAccount()
                signIn = nil
            } catch is CancellationError {
                // Closed, or asked again.
            } catch {
                if !Task.isCancelled { signIn = .failed(Self.problem(error)) }
            }
        }
    }

    /// Signs in the way the `gh` command on this Mac is signed in.
    func connectWithGh() {
        signInTask?.cancel()
        signIn = .usingGh
        let hub = hub
        signInTask = Task {
            do {
                try await offMain { try hub.signInWithGh() }
                try Task.checkCancellation()
                await loadAccount()
                signIn = nil
            } catch is CancellationError {
                // Closed, or asked again.
            } catch {
                if !Task.isCancelled { signIn = .failed(Self.problem(error)) }
            }
        }
    }

    func cancelSignIn() {
        if isPretending { return }
        signInTask?.cancel()
        signInTask = nil
        signIn = nil
    }

    func disconnect() async {
        let hub = hub
        do {
            try await offMain { try hub.signOut() }
            repositories = .idle
            preview = .idle
            await loadAccount()
        } catch {
            account = .failed(Self.problem(error))
        }
    }

    // MARK: Repositories and issues

    func loadRepositories() async {
        if isPretending { return }
        repositoriesAsked += 1
        let asked = repositoriesAsked, hub = hub
        repositories = .loading
        let answer: Loading<[GitHubRepository]>
        do {
            answer = .loaded(try await offMain { try hub.repositories() })
        } catch {
            answer = .failed(Self.problem(error))
        }
        if asked == repositoriesAsked { repositories = answer }
    }

    func loadPreview(projectID: String) async {
        if isPretending { return }
        previewsAsked += 1
        let asked = previewsAsked, hub = hub
        preview = .loading
        let answer: Loading<GitHubPreview>
        do {
            answer = .loaded(try await offMain { try hub.preview(projectId: projectID) })
        } catch {
            answer = .failed(Self.problem(error))
        }
        if asked == previewsAsked { preview = answer }
    }

    // MARK: Pictures

    #if TEST_TOOLS
    /// Snapshot runs show states made up here: nothing is asked of GitHub or the Keychain.
    private(set) var isPretending = false

    func pretend(account: Account, signIn: SignIn? = nil, repositories: Loading<[GitHubRepository]> = .idle,
                 preview: Loading<GitHubPreview> = .idle) {
        isPretending = true
        self.account = account
        self.signIn = signIn
        self.repositories = repositories
        self.preview = preview
    }

    func pretend(links: [String: GitHubLink], tasks: [String: GitHubTask], projectsWithFolder: Set<String>) {
        isPretending = true
        self.links = links
        self.tasks = tasks
        self.projectsWithFolder = projectsWithFolder
    }

    func stopPretending() {
        isPretending = false
        account = .unknown
        signIn = nil
        repositories = .idle
        preview = .idle
    }
    #else
    private var isPretending: Bool { false }
    #endif
}

/// Which of a repository's issues an import takes: those with the chosen label, less the ones unticked.
struct IssueChoice {
    var label: String?
    var skipped: Set<Int64> = []

    func shown(_ issues: [GitHubIssue]) -> [GitHubIssue] {
        guard let label else { return issues }
        return issues.filter { $0.labels.contains(label) }
    }

    func chosen(_ issues: [GitHubIssue]) -> [GitHubIssue] {
        shown(issues).filter { !skipped.contains($0.number) }
    }

    /// Ticks or unticks every issue in the list. One hidden by the label keeps its tick.
    mutating func setAll(_ ticked: Bool, of issues: [GitHubIssue]) {
        let numbers = shown(issues).map(\.number)
        if ticked { skipped.subtract(numbers) } else { skipped.formUnion(numbers) }
    }

    static func labels(of issues: [GitHubIssue]) -> [String] {
        Set(issues.flatMap(\.labels)).sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    static func count(_ number: Int) -> String {
        number == 1 ? "1 Issue" : "\(number) Issues"
    }
}

extension GitHubPullState {
    var title: String {
        switch self {
        case .draft: "Draft"
        case .open: "Open"
        case .changesRequested: "Changes requested"
        case .approved: "Approved"
        case .merged: "Merged"
        case .closed: "Closed"
        }
    }

    var symbol: String {
        switch self {
        case .draft, .open, .approved: "arrow.triangle.pull"
        case .changesRequested: "exclamationmark.triangle.fill"
        case .merged: "arrow.triangle.merge"
        case .closed: "xmark.circle"
        }
    }

    var color: Color {
        switch self {
        case .draft, .open, .closed: .secondary
        case .changesRequested: .orange
        case .approved: .green
        case .merged: .purple
        }
    }
}

extension GitHubTask {
    /// `#24 · Approved`: the issue, or the pull request when there is none, and how far it is.
    /// `nil` when the task has only a branch.
    var chip: String? {
        if let pull { return "\(issue.isEmpty ? "#\(pull.number)" : issue) · \(pull.state.title)" }
        return issue.isEmpty ? nil : issue
    }

    /// `@kofi, @efua`.
    static func names(_ logins: [String]) -> String {
        logins.map { "@\($0)" }.joined(separator: ", ")
    }

    /// `@kofi +1` on a card: who has the issue on GitHub. A card that `showsMe` as its assignee
    /// already doesn't say the person here twice.
    func peopleChip(showsMe: Bool) -> String? {
        let others = people.count - (showsMe && isMine ? 1 : 0)
        // The core puts the person here last, so the first is someone else whenever there is one.
        guard others > 0, let first = people.first else { return nil }
        return others == 1 ? "@\(first)" : "@\(first) +\(others - 1)"
    }
}
