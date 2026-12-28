import AppKit
import OpenBoardCore
import UserNotifications

/// System notifications about the Inbox. macOS asks whether they are allowed when the first one is due,
/// not before. A click opens the item.
final class Notices: NSObject, UNUserNotificationCenterDelegate {
    nonisolated private static let taskKey = "task"
    private let model: AppModel

    init(model: AppModel) {
        self.model = model
        super.init()
        UNUserNotificationCenter.current().delegate = self
        model.inbox.tell = { [weak self] notices in self?.ask(notices) }
    }

    private func ask(_ notices: [InboxNotice]) {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { @Sendable isAllowed, _ in
            guard isAllowed else { return }
            Task { @MainActor in self.show(notices) }
        }
    }

    private func show(_ notices: [InboxNotice]) {
        for notice in notices {
            let content = UNMutableNotificationContent()
            content.title = notice.title
            content.body = notice.body
            content.userInfo = [Self.taskKey: notice.taskID]
            UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
        }
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let taskID = response.notification.request.content.userInfo[Self.taskKey] as? String ?? ""
        Task { @MainActor in
            NSApp.activate()
            model.openNotice(taskID)
        }
        completionHandler()
    }
}
