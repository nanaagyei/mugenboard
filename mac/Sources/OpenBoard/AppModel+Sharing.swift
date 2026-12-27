import Foundation
import OpenBoardCore

/// What a person does with a shared project from the window. Everything that runs Git or opens the
/// Keychain is off the main thread; `SharingViews.swift` shows it.
extension AppModel {
    func isShared(_ project: Project?) -> Bool {
        sharing.shared(project?.id) != nil
    }

    /// Share Project…, or who is in it once it's shared.
    func showSharing(of project: Project) {
        if isShared(project) { showPeople(of: project) } else { sharingSheet = .share(project) }
    }

    /// People are a section of Project Settings.
    func showPeople(of project: Project) {
        projectBeingEdited = self.project(withID: project.id) ?? project
    }

    /// Only shows what the invitation is for: joining takes a click there.
    func openLink(_ url: URL) {
        guard url.scheme?.lowercased() == "mugen" else { return }
        sharingSheet = .join(link: url.absoluteString)
    }

    /// Who is in, and the open invitations. Read from the store, so views redraw with it.
    func sharingPeople(of project: Project) -> SharingPeople? {
        _ = storeRevision
        return sharing.people(of: project.id)
    }

    func canInvite(to project: Project?) -> Bool {
        sharing.shared(project?.id)?.isOwner ?? false
    }

    func canSyncShared(_ project: Project?) -> Bool {
        guard let shared = sharing.shared(project?.id) else { return false }
        return !shared.isOut && sharing.working[project?.id ?? ""] == nil
    }

    func syncShared(_ project: Project) {
        guard let number = sharing.shared(project.id)?.number else { return }
        Task { await tellOthers(of: project, "Syncing…") { hub, _ in try hub.sync(number: number) } }
    }

    /// Something the others have to hear of. `said` shows meanwhile, and what went wrong after.
    @discardableResult
    func tellOthers(
        of project: Project, _ said: String, _ job: @escaping @Sendable (SharingHub, String) throws -> Void
    ) async -> Bool {
        guard !sharing.isPretending, sharing.working[project.id] == nil else { return false }
        let hub = sharing.hub, id = project.id
        sharing.working[id] = said
        defer {
            sharing.working[id] = nil
            reload()
        }
        do {
            try await offMain { try job(hub, id) }
            return true
        } catch {
            errorMessage = error.userMessage
            return false
        }
    }

    /// Looks who asks to join, for as long as the caller's view shows. A failure is in the project's line.
    func keepLookingForRequests(of project: Project) async {
        let hub = sharing.hub, id = project.id
        while !Task.isCancelled, !sharing.isPretending {
            if sharing.working[id] == nil {
                _ = try? await offMain { try hub.look(projectId: id) }
                sharing.reload()
            }
            try? await Task.sleep(for: .seconds(10))
        }
    }

    /// Asks again whether this Mac was let in, for as long as the caller's view shows.
    func keepAskingToJoin(_ number: String) async {
        let hub = sharing.hub
        while !Task.isCancelled, !sharing.isPretending {
            try? await Task.sleep(for: .seconds(10))
            guard !Task.isCancelled else { return }
            try? await offMain { try hub.sync(number: number) }
            reload()
        }
    }

    /// Saves the name the others see. Returns what is wrong with it, or nothing once it's saved.
    func problemSaving(name: String) -> String? {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return "Enter your name first." }
        guard name != profile.name else { return nil }
        var wanted = profile
        wanted.name = name
        do {
            _ = try store.setProfile(profile: wanted)
        } catch {
            return error.userMessage
        }
        reloadTasks()
        return nil
    }

    /// What two people changed on this item at the same time, until someone here looked at both.
    func clashes(of task: TaskItem?) -> [SharingClash] {
        guard let task, isShared(project(of: task)) else { return [] }
        _ = storeRevision
        return sharing.clashes(of: task.id)
    }

    func settle(_ clash: SharingClash, of task: TaskItem, swap: Bool) {
        attempt { try sharing.hub.settleClash(taskId: task.id, field: clash.field, swap: swap) }
        reload()
    }

    /// Asks before deleting a project. A shared one is left instead, so the others hear of it.
    func requestDelete(_ project: Project) {
        if isShared(project) { sharingSheet = .leave(project) } else { projectPendingDeletion = project }
    }
}
