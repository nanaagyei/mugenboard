import Foundation
import OpenBoardCore

extension NewVersion: Identifiable {
    public var id: String { version }
}

/// Whether a newer Mugen is out. The core asks GitHub, once a day and only after a yes; a build from
/// source has no version to compare and shows nothing.
extension AppModel {
    /// The sidebar asks once whether Mugen may look.
    var asksAboutUpdates: Bool {
        update.map { !$0.current.isEmpty && $0.permission == .notAsked } ?? false
    }

    /// The version the sidebar tells about, until the person puts it away.
    var newVersion: NewVersion? {
        update?.newVersion.flatMap { $0.isHidden ? nil : $0 }
    }

    func reloadUpdate() {
        guard !isPretendingUpdate else { return }
        let now = try? store.updateState()
        if now != update { update = now }
    }

    /// Asked now and then: looks when it may and a day has passed. Being offline is nobody's business.
    func lookForUpdate() {
        guard !isPretendingUpdate, (try? store.updateCheckIsDue()) == true else { return }
        checkForUpdate(isQuiet: true)
    }

    func allowUpdateChecks(_ allowed: Bool) {
        attempt { try store.allowUpdateChecks(allowed: allowed) }
        reloadUpdate()
        if allowed { lookForUpdate() }
    }

    func checkForUpdate(isQuiet: Bool = false) {
        guard !isCheckingForUpdate, !isPretendingUpdate else { return }
        isCheckingForUpdate = true
        updateProblem = nil
        let path = storePath
        Task {
            do {
                // A store of its own: the network can take a while.
                _ = try await offMain { try ProjectStore.open(path: path).checkForUpdate() }
            } catch {
                if !isQuiet { updateProblem = error.userMessage }
            }
            isCheckingForUpdate = false
            reloadUpdate()
        }
    }

    /// The menu's Check for Updates…: shows the answer where the switch is.
    func showUpdates() {
        showSettings(.general, at: SettingEntry.updates.id)
        if update?.current.isEmpty == false { checkForUpdate() }
    }

    func hideNewVersion() {
        guard let version = newVersion?.version else { return }
        attempt { try store.hideUpdate(version: version) }
        reloadUpdate()
    }
}
