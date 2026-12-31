import AppKit
import OpenBoardCore
import UserNotifications

/// System notifications about the Inbox, due dates, and weekly limits. macOS asks whether they are allowed when a
/// reminder is turned on or the first one is due, not before. A click opens the item.
final class Notices: NSObject, UNUserNotificationCenterDelegate {
    nonisolated private static let taskKey = "task"
    /// Reminders have buttons, by what they can be about: one item that can wait, one that is due later, several.
    nonisolated private static let dueKinds = ["due", "due-later", "due-several"]
    nonisolated private static let limits = "limits"
    nonisolated private static let stillOpen = "still-open"
    nonisolated private static let done = "done"
    nonisolated private static let tomorrow = "tomorrow"
    private weak var model: AppModel?

    private struct Note: Sendable {
        let title: String
        let body: String
        let taskID: String
        /// Which buttons it has; empty for none.
        let kind: String
    }

    init(model: AppModel) {
        self.model = model
        super.init()
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        let open = UNNotificationAction(identifier: "open", title: "Open", options: .foreground)
        let done = UNNotificationAction(identifier: Self.done, title: "Done")
        let tomorrow = UNNotificationAction(identifier: Self.tomorrow, title: "Tomorrow")
        let buttons = [[open, done, tomorrow], [open, done], [open]]
        center.setNotificationCategories(Set(zip(Self.dueKinds, buttons).map { kind, actions in
            UNNotificationCategory(identifier: kind, actions: actions, intentIdentifiers: [])
        }))
        model.inbox.tell = { [weak self] notices in
            self?.show(notices.map { Note(title: $0.title, body: $0.body, taskID: $0.taskID, kind: "") })
        }
    }

    func show(_ reminders: [Reminder]) {
        show(reminders.map { reminder in
            let kind = Self.dueKinds[reminder.taskId.isEmpty ? 2 : reminder.canPostpone ? 0 : 1]
            return Note(title: reminder.title, body: reminder.body, taskID: reminder.taskId, kind: kind)
        })
    }

    /// A weekly limit is close, or reached.
    func show(usage words: [String]) {
        show(words.map { Note(title: "Weekly limit", body: $0, taskID: "", kind: Self.limits) })
    }

    /// The window closed for the first time with Mugen in the menu bar. A click brings it back.
    func showStillOpen() {
        show([Note(title: "Mugen is still open", body: "It stays in the menu bar. To quit, click its icon there.", taskID: "", kind: Self.stillOpen)])
    }

    /// macOS asks the person once, and later answers for them.
    func askPermission() {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { @Sendable _, _ in }
    }

    private func show(_ notes: [Note]) {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { @Sendable isAllowed, _ in
            guard isAllowed else { return }
            Task { @MainActor in notes.forEach(Self.send) }
        }
    }

    private static func send(_ note: Note) {
        let content = UNMutableNotificationContent()
        content.title = note.title
        content.body = note.body
        content.userInfo = [taskKey: note.taskID]
        content.categoryIdentifier = note.kind
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
    }

    /// Reminders show while Mugen is in front too; the Inbox sends none then.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list, .sound])
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let content = response.notification.request.content
        let taskID = content.userInfo[Self.taskKey] as? String ?? ""
        let kind = content.categoryIdentifier
        let action = response.actionIdentifier
        Task { @MainActor in self.chose(action, taskID: taskID, kind: kind) }
        completionHandler()
    }

    private func chose(_ action: String, taskID: String, kind: String) {
        guard let model else { return }
        switch action {
        // These two leave the person where they are.
        case Self.done: model.finishReminded(taskID)
        case Self.tomorrow: model.postponeReminded(taskID)
        case UNNotificationDismissActionIdentifier: break
        default:
            MainWindow.comeForward()
            if kind == Self.stillOpen {
                break
            } else if kind == Self.limits {
                model.destination = .agents
            } else if Self.dueKinds.contains(kind) {
                model.openReminder(taskID)
            } else {
                model.openNotice(taskID)
            }
        }
    }
}
