import AppKit
import OpenBoardCore
import SwiftUI

/// What a person does with GitHub from the window: linking and importing (`GitHubSheet`), Sync Now,
/// Create GitHub Issue, and Start Work. Everything that reaches GitHub or runs Git is off the main thread.
extension AppModel {
    /// Assigns an item to the person here, and its issue on GitHub. Asks before they join someone.
    func take(_ task: TaskItem, join: Bool) {
        let others = attempt { try gitHub.hub.assignMe(taskId: task.id, join: join) }
        reloadTasks()
        guard let others else { return }
        if others.isEmpty { return tellGitHub(about: task) }
        Task {
            // A sheet the item was saved from has to be gone first.
            try? await Task.sleep(for: .milliseconds(isPresentingSomething ? 500 : 0))
            joining = JoinQuestion(task: task, logins: others)
        }
    }

    /// Syncs the item's project in the background, so GitHub hears who has it now and not within a
    /// minute. What goes wrong shows with the item and the project.
    func tellGitHub(about task: TaskItem) {
        let id = task.projectId, hub = gitHub.hub
        guard gitHub.links[id] != nil, gitHub.tasks[task.id]?.issue.isEmpty == false, gitHub.busy.insert(id).inserted else { return }
        Task {
            _ = try? await offMain { try hub.syncNow(projectId: id) }
            gitHub.busy.remove(id)
            reload()
        }
    }

    /// Replaces the issue's title and description with the ones here, or the ones here with the issue's.
    func settleWords(of task: TaskItem, send: Bool) {
        guard gitHub.busy.insert(task.id).inserted else { return }
        let hub = gitHub.hub, id = task.id
        Task {
            defer {
                gitHub.busy.remove(id)
                reload()
            }
            do {
                if send {
                    try await offMain { try hub.sendWords(taskId: id) }
                } else {
                    try await offMain { try hub.useGithubWords(taskId: id) }
                }
            } catch {
                gitHubFailed(error, project: project(of: task))
            }
        }
    }

    func setAddsNewIssues(_ on: Bool, in project: Project) {
        attempt { try gitHub.hub.setAddsNew(projectId: project.id, on: on) }
        reload()
    }

    func setSendsAllWords(_ on: Bool, in project: Project) {
        attempt { try gitHub.hub.setSendsAll(projectId: project.id, on: on) }
        reload()
    }

    /// Opens the project's GitHub sheet: signing in, choosing a repository, or its issues to import,
    /// whichever comes next.
    func showGitHub(for project: Project, connectingAgain: Bool = false, addingAll: Bool = false) {
        addsAllIssues = addingAll
        gitHubProject = project
        if connectingAgain { gitHub.connect() }
    }

    /// Opens the GitHub sheet to make a project of a repository.
    func addFromGitHub() {
        addsAllIssues = false
        isAddingFromGitHub = true
    }

    func isLinkedToGitHub(_ project: Project?) -> Bool {
        project.map { gitHub.links[$0.id] != nil } ?? false
    }

    func canSyncGitHub(_ project: Project?) -> Bool {
        project.map { gitHub.links[$0.id] != nil && !gitHub.busy.contains($0.id) } ?? false
    }

    /// Syncs now. Returns what it did, a line each, or `nil` when it failed, which is shown.
    func syncGitHub(_ project: Project) async -> [String]? {
        guard gitHub.busy.insert(project.id).inserted else { return nil }
        defer {
            gitHub.busy.remove(project.id)
            reload()
        }
        let hub = gitHub.hub, id = project.id
        do {
            let lines = try await offMain { try hub.syncNow(projectId: id) }
            return lines.isEmpty ? ["Everything is the same on both sides."] : lines
        } catch {
            gitHubFailed(error, project: project)
            return nil
        }
    }

    /// Sync Now from the menu bar or ⌘K, which says what it did in a message.
    func syncGitHubAndTell(_ project: Project) {
        Task {
            if let lines = await syncGitHub(project) { gitHubNotice = lines.joined(separator: "\n") }
        }
    }

    func unlinkGitHub(_ project: Project) {
        attempt { try gitHub.hub.unlink(projectId: project.id) }
        reload()
    }

    /// A finished item can still get an issue; it is made closed.
    func canCreateGitHubIssue(_ task: TaskItem?) -> Bool {
        guard let task, gitHub.links[task.projectId] != nil, !gitHub.busy.contains(task.id) else { return false }
        return gitHub.tasks[task.id]?.issue.isEmpty ?? true
    }

    func createGitHubIssue(for task: TaskItem) {
        guard gitHub.busy.insert(task.id).inserted else { return }
        let hub = gitHub.hub, id = task.id
        Task {
            defer {
                gitHub.busy.remove(id)
                reload()
            }
            do {
                try await offMain { try hub.createIssue(taskId: id) }
            } catch {
                gitHubFailed(error, project: project(of: task))
            }
        }
    }

    /// Work can start on an open item of a project with a local folder, and again once the branch's
    /// folder was removed.
    func canStartWork(_ task: TaskItem?) -> Bool {
        guard let task, task.status != .done, gitHub.projectsWithFolder.contains(task.projectId) else { return false }
        return gitHub.tasks[task.id].map { $0.branch.isEmpty || !$0.hasFolder } ?? true
    }

    /// Shows a failure. When signing in is the way out, the project's GitHub sheet offers it.
    private func gitHubFailed(_ error: Error, project: Project?) {
        let problem = GitHubModel.problem(error)
        if problem.needsSignIn, let project, !isPresentingSomething {
            showGitHub(for: project)
        } else {
            errorMessage = problem.message
        }
    }
}

/// Someone has the issue on GitHub that the person here wants to take.
struct JoinQuestion {
    let task: TaskItem
    let logins: [String]

    var title: String {
        "\(GitHubTask.names(logins)) \(logins.count == 1 ? "has" : "have") this issue. Join them?"
    }
}

extension GitHubTask {
    /// Whether the branch's folder is still where it was made.
    var hasFolder: Bool {
        var isDirectory: ObjCBool = false
        return FileManager.default.fileExists(atPath: folder, isDirectory: &isDirectory) && isDirectory.boolValue
    }
}

func copyToPasteboard(_ text: String) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
}
