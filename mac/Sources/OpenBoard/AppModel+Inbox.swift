import Foundation
import OpenBoardCore

/// Comments, and the Inbox. `CommentsViews.swift` and `InboxViews.swift` show them.
extension AppModel {
    /// Only shared projects have others who write.
    var hasInbox: Bool { !sharing.projects.isEmpty || !inbox.inbox.entries.isEmpty }

    func reloadInbox() {
        guard !inbox.isPretending else { return }
        let arrived = attempt { try store.inboxToTell() } ?? []
        if !arrived.isEmpty, !inbox.isInFront, defaults.bool(forKey: SettingKey.notifiesInbox) {
            inbox.tell(InboxNotice.notices(for: arrived))
        }
        readInbox()
    }

    func readInbox() {
        guard !inbox.isPretending else { return }
        inbox.show(attempt { try store.inbox() } ?? InboxModel.nothing)
    }

    /// Mugen came to the front, or went behind another app.
    func isInFrontChanged(_ isInFront: Bool) {
        inbox.isInFront = isInFront
        if isInFront { lookAtSelected() }
    }

    func showInbox() {
        if hasInbox { destination = .inbox }
    }

    func markInboxRead() {
        guard inbox.inbox.unread > 0 else { return }
        attempt { try store.seeInbox(through: inbox.inbox.through) }
        readInbox()
    }

    func open(_ entry: InboxEntry) {
        attempt { try store.seeInboxEntry(id: entry.id) }
        readInbox()
        openItem(of: entry)
    }

    /// What a click on a notification opens: its item, or the Inbox.
    func openNotice(_ taskID: String) {
        let entry = inbox.inbox.entries.first { $0.taskId == taskID }
        if entry.map(openItem) != true { showInbox() }
    }

    @discardableResult
    private func openItem(of entry: InboxEntry) -> Bool {
        guard project(withID: entry.projectId) != nil,
              let task = tasks(forProject: entry.projectId).first(where: { $0.id == entry.taskId })
        else { return false }
        inbox.isAskedForComments = entry.reason != .assigned
        open(task)
        return true
    }

    /// Read from the store, so views redraw with it.
    func comments(on taskID: String) -> [Comment] {
        _ = storeRevision
        #if TEST_TOOLS
        if inbox.isPretending { return inbox.pretendedComments[taskID] ?? [] }
        #endif
        return (try? store.comments(taskId: taskID)) ?? []
    }

    /// Who to suggest for the comment up to the caret.
    func mentionChoices(in projectID: String, before: String) -> MentionChoices {
        guard before.contains("@"), let found = try? store.mentionChoices(projectId: projectID, before: before) else {
            return MentionChoices(typed: "", people: [])
        }
        return found
    }

    /// Adds the comment that is typed below an item, or saves the one being edited.
    func sendComment(on taskID: String) {
        guard let draft = inbox.drafts[taskID], !draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let sent = attempt {
            if let id = draft.editing { return try store.editComment(id: id, text: draft.text) }
            return try store.addComment(taskId: taskID, text: draft.text)
        }
        guard sent != nil else { return }
        inbox.drafts[taskID] = nil
        reloadTasks()
    }

    func deleteComment(_ comment: Comment) {
        attempt { try store.deleteComment(id: comment.id) }
        if inbox.drafts[comment.taskId]?.editing == comment.id { inbox.drafts[comment.taskId] = nil }
        reloadTasks()
    }
}
