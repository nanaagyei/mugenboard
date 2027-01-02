#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// GitHub's screens in snapshot runs, with made-up repositories and issues: nothing is asked of
/// GitHub or the Keychain. Saves `github-*.png` and `settings-github-*.png`, and logs `GITHUB` lines.
extension SnapshotRunner {
    private static let account = GitHubModel.Account.signedIn(GitHubAccount(login: "ama", usesGh: false))

    private static let repositories = [
        GitHubRepository(name: "acme/web", isPrivate: false),
        GitHubRepository(name: "acme/donations", isPrivate: true),
        GitHubRepository(name: "ama/field-notes", isPrivate: true),
    ]

    private static let preview = GitHubPreview(
        repository: "acme/web",
        issues: [
            GitHubIssue(number: 31, title: "Header overlaps the menu on small screens", labels: ["bug"], people: ["kofi"]),
            GitHubIssue(number: 30, title: "Add a page for volunteers", labels: ["feature", "content"], people: []),
            GitHubIssue(number: 27, title: "Images load slowly on mobile data, above all in the photo gallery of last year’s events",
                        labels: ["performance"], people: []),
            GitHubIssue(number: 1204, title: "Translate the donation form", labels: [], people: []),
        ],
        alreadyLinked: 3
    )

    private static let lostAccess = GitHubProblem(
        message: "Mugen can’t reach acme/web any more.", needsAccess: true, needsSignIn: false)

    static func captureGitHub(model: AppModel, window: NSWindow, output: URL) async {
        guard let project = model.projects.first else { return }
        model.destination = .project(project.id)
        model.projectTab = .workItems
        let gitHub = model.gitHub
        let link = GitHubLink(repository: "acme/web", problem: nil, addsNew: false, sendsAll: false)

        // The sheet at each step, and what can go wrong.
        let steps: [(String, () -> Void)] = [
            ("connect", { gitHub.pretend(account: .signedOut) }),
            ("code", { gitHub.pretend(account: .signedOut, signIn: .waiting(code)) }),
            ("expired", { gitHub.pretend(account: .signedOut, signIn: .failed(GitHubProblem(
                message: "The code expired before it was entered.", needsAccess: false, needsSignIn: true))) }),
            ("repositories", { gitHub.pretend(account: account, repositories: .loaded(repositories)) }),
            ("no-repositories", { gitHub.pretend(account: account, repositories: .loaded([])) }),
        ]
        gitHub.pretend(links: [:], tasks: [:], projectsWithFolder: [])
        for (name, set) in steps {
            set()
            await captureGitHubSheet(model: model, window: window, output: output, name: name) { model.showGitHub(for: project) }
        }
        gitHub.pretend(account: account, repositories: .loaded(repositories))
        await captureGitHubSheet(model: model, window: window, output: output, name: "add-project") { model.addFromGitHub() }
        gitHub.pretend(links: [project.id: link], tasks: [:], projectsWithFolder: [project.id])
        let imports: [(String, Loading<GitHubPreview>)] = [
            ("import", .loaded(preview)),
            ("nothing-to-import", .loaded(GitHubPreview(repository: "acme/web", issues: [], alreadyLinked: 12))),
            ("lost-access", .failed(lostAccess)),
        ]
        for (name, state) in imports {
            gitHub.pretend(account: account, preview: state)
            await captureGitHubSheet(model: model, window: window, output: output, name: name) { model.showGitHub(for: project) }
        }

        gitHub.pretend(account: account, preview: .loaded(preview))
        await captureGitHubSheet(model: model, window: window, output: output, name: "add-all") {
            model.showGitHub(for: project, addingAll: true)
        }

        // One sheet at a time, GitHub's too.
        press("g", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(900))
        let opened = model.gitHubProject != nil
        press("n", [.command])
        try? await Task.sleep(for: .milliseconds(900))
        let swapped = model.gitHubProject == nil && model.taskDraft != nil
        model.taskDraft = nil
        try? await Task.sleep(for: .milliseconds(500))
        if !(opened && swapped) { failures += 1 }
        log("\(opened && swapped ? "" : "FAIL ")GITHUB ⇧⌘G opened the sheet \(opened), then ⌘N took its place \(swapped)")

        // Cards and the task panel: an issue under review, a branch, and an item with neither.
        let tasks = model.tasks.filter { $0.projectId == project.id && $0.status != .done }
        if tasks.count >= 4 {
            let pull = { (number: Int64, state: GitHubPullState) in
                GitHubPull(number: number, title: "Fix the header on small screens",
                           url: "https://github.com/acme/web/pull/\(number)", state: state)
            }
            let folder = NSTemporaryDirectory()
            let states: [GitHubTask] = [
                GitHubTask(issue: "#31", issueUrl: "https://github.com/acme/web/issues/31", isDisconnected: false,
                           pull: pull(33, .approved), branch: "fix/31-header-on-small-screens", folder: folder,
                           people: ["ama"], isMine: true, isHeld: false, hasOwnWords: false),
                GitHubTask(issue: "#30", issueUrl: "https://github.com/acme/web/issues/30", isDisconnected: false,
                           pull: pull(35, .changesRequested), branch: "feat/30-volunteers", folder: "",
                           people: ["efua", "kofi"], isMine: false, isHeld: false, hasOwnWords: true),
                GitHubTask(issue: "#27", issueUrl: "https://github.com/acme/web/issues/27", isDisconnected: true,
                           pull: nil, branch: "", folder: "", people: [], isMine: false, isHeld: false, hasOwnWords: false),
            ]
            let found = Dictionary(uniqueKeysWithValues: zip(tasks.map(\.id), states))
            gitHub.pretend(links: [project.id: GitHubLink(repository: "acme/web", problem: lostAccess, addsNew: true, sendsAll: false)],
                           tasks: found, projectsWithFolder: [project.id])
            for (mode, appearance) in modes {
                NSApp.appearance = NSAppearance(named: appearance)
                for (index, name) in ["review", "changes", "disconnected", "unlinked"].enumerated() {
                    model.selectedTaskID = tasks[index].id
                    try? await Task.sleep(for: .milliseconds(600))
                    capture(window, to: output.appending(path: "github-task-\(name)-\(mode).png"))
                }
            }
            await captureGitHubSheet(model: model, window: window, output: output, name: "start-work") {
                model.taskStartingWork = tasks[3]
            }
            // The branch it suggests needs a real folder, so this shows what a missing one looks like.
            await captureGitHubSheet(model: model, window: window, output: output, name: "start-with-agent") {
                model.taskStartingAgent = tasks[3]
            }
            model.selectedTaskID = nil
        }
        await captureGitHubSheet(model: model, window: window, output: output, name: "project-settings") {
            model.projectBeingEdited = project
        }
        NSApp.appearance = nil
    }

    /// Settings › GitHub, connecting and connected. It ends with GitHub as the store has it.
    static func captureGitHubSettings(model: AppModel, settings: NSWindow, mode: String, output: URL) async {
        model.defaults.set(SettingsTab.gitHub.rawValue, forKey: SettingKey.settingsTab)
        let steps: [(String, GitHubModel.Account, GitHubModel.SignIn?)] = [
            ("signed-out", .signedOut, nil),
            ("code", .signedOut, .waiting(code)),
            ("connected", account, nil),
        ]
        for (name, state, signIn) in steps {
            model.gitHub.pretend(account: state, signIn: signIn)
            try? await Task.sleep(for: .milliseconds(600))
            capture(settings, to: output.appending(path: "settings-github-\(name)-\(mode).png"))
        }
    }

    private static let code = GitHubCode(
        code: "WDJB-MJHT", url: "https://github.com/login/device", expiresIn: 900, interval: 5)

    private static func captureGitHubSheet(
        model: AppModel, window: NSWindow, output: URL, name: String, open: () -> Void
    ) async {
        await captureSheets(window: window, output: output) {
            open()
        } dismiss: {
            model.gitHubProject = nil
            model.isAddingFromGitHub = false
            model.taskStartingWork = nil
            model.taskStartingAgent = nil
            model.projectBeingEdited = nil
        } name: { "github-\(name)-\($0)" }
    }
}
#endif
