import AppKit
import OpenBoardCore
import SwiftUI

/// What a person does with GitHub from the window: linking and importing (`GitHubSheet`), Sync Now,
/// Create GitHub Issue, and Start Work. Everything that reaches GitHub or runs Git is off the main thread.
extension AppModel {
    /// Opens the project's GitHub sheet: signing in, choosing a repository, or its issues to import,
    /// whichever comes next.
    func showGitHub(for project: Project, connectingAgain: Bool = false) {
        gitHubProject = project
        if connectingAgain { gitHub.connect() }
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
