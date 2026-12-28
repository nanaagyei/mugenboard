import Foundation
import OpenBoardCore

/// Reminders for due dates. The core decides what is due to be told and tells each once; `Notices` shows it.
extension AppModel {
    /// Nine in the morning, in minutes after midnight.
    static let usualReminder: UInt32 = 9 * 60

    /// Asked once a minute, so also soon after the Mac woke up.
    func tellReminders() {
        // The core tells each once, so ask only when there is someone to show it.
        guard let notices else { return }
        let due = attempt { try store.remindersToTell() } ?? []
        if !due.isEmpty { notices.show(due) }
    }

    var reminderSettings: ReminderSettings {
        (try? store.reminderSettings()) ?? ReminderSettings(isOn: false, minute: Self.usualReminder)
    }

    func setReminderSettings(_ settings: ReminderSettings) {
        attempt { try store.setReminderSettings(settings: settings) }
        if settings.isOn { notices?.askPermission() }
    }

    /// Read from the store, so views redraw with it.
    func reminder(of task: TaskItem) -> TaskReminder? {
        _ = storeRevision
        return (try? store.taskReminder(taskId: task.id)) ?? nil
    }

    func canBeReminded(of task: TaskItem?) -> Bool {
        task.map { $0.dueDate != nil && $0.status != .done } ?? false
    }

    /// No days takes the reminder away. The time stays as it was, or is the usual one.
    func setReminder(of task: TaskItem, daysBefore: UInt32?, minute: UInt32? = nil) {
        if let daysBefore {
            let minute = minute ?? reminder(of: task)?.minute ?? Self.usualReminder
            attempt { try store.setTaskReminder(reminder: TaskReminder(taskId: task.id, daysBefore: daysBefore, minute: minute)) }
            notices?.askPermission()
        } else {
            attempt { try store.removeTaskReminder(taskId: task.id) }
        }
        reloadTasks()
    }

    /// What a click on a reminder opens: its item, or Home when it's gone or there are several.
    func openReminder(_ taskID: String) {
        if let task = remindedTask(taskID) { open(task) } else { destination = .home }
    }

    func finishReminded(_ taskID: String) {
        guard remindedTask(taskID) != nil else { return }
        attempt { try store.setTaskStatus(id: taskID, status: .done) }
        reloadTasks()
    }

    func postponeReminded(_ taskID: String) {
        guard remindedTask(taskID) != nil else { return }
        attempt { try store.postponeTask(id: taskID) }
        reloadTasks()
    }

    /// The item of a notification, which can be from days ago.
    private func remindedTask(_ taskID: String) -> TaskItem? {
        projects.lazy.compactMap { project in self.tasks(forProject: project.id).first { $0.id == taskID } }.first
    }
}
