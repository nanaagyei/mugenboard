import OpenBoardCore
import SwiftUI

/// When to be reminded of a work item: off, or a time on its due date or the day before.
struct ReminderControl: View {
    let model: AppModel
    let task: TaskItem

    var body: some View {
        let reminder = model.reminder(of: task)
        HStack(spacing: 6) {
            if let reminder {
                TimeOfDayPicker(title: "Time of the reminder", minute: reminder.minute) {
                    model.setReminder(of: task, daysBefore: reminder.daysBefore, minute: $0)
                }
            }
            Menu {
                ReminderChoices(model: model, task: task)
            } label: {
                Text(reminder.map { $0.daysBefore == 0 ? "On the day" : "The day before" } ?? "Off")
            }
            .glassMenu()
            .controlSize(.small)
            .fixedSize()
            .accessibilityLabel("Remind me")
        }
    }
}

/// The choices of the panel's menu and the Task menu.
struct ReminderChoices: View {
    let model: AppModel
    let task: TaskItem

    var body: some View {
        let chosen = model.reminder(of: task)?.daysBefore
        Toggle("Off", isOn: choice(nil, chosen))
        Toggle("On the Day", isOn: choice(0, chosen))
            .keyboardShortcut("d", modifiers: [.command, .shift])
        Toggle("The Day Before", isOn: choice(1, chosen))
    }

    private func choice(_ days: UInt32?, _ chosen: UInt32?) -> Binding<Bool> {
        Binding(get: { chosen == days }, set: { _ in model.setReminder(of: task, daysBefore: days) })
    }
}

/// A local time as minutes after midnight.
struct TimeOfDayPicker: View {
    let title: String
    let minute: UInt32
    let save: (UInt32) -> Void

    var body: some View {
        DatePicker(title, selection: time, displayedComponents: .hourAndMinute)
            .labelsHidden()
            .datePickerStyle(.field)
            .fixedSize()
    }

    /// On a day without a clock change, so every time exists.
    private static let day = DateComponents(year: 2001, month: 1, day: 1)

    private var time: Binding<Date> {
        Binding {
            var parts = Self.day
            (parts.hour, parts.minute) = (Int(minute) / 60, Int(minute) % 60)
            return Calendar.current.date(from: parts) ?? .now
        } set: { date in
            let parts = Calendar.current.dateComponents([.hour, .minute], from: date)
            save(UInt32((parts.hour ?? 0) * 60 + (parts.minute ?? 0)))
        }
    }
}

/// The switch in Settings for the notification each morning, and its time.
struct MorningReminderSettings: View {
    let model: AppModel
    @ViewState private var settings = ReminderSettings(isOn: false, minute: AppModel.usualReminder)

    var body: some View {
        Toggle(isOn: Binding(get: { settings.isOn }, set: { save(ReminderSettings(isOn: $0, minute: settings.minute)) })) {
            Text(SettingEntry.morningReminder.title)
            Text("One notification with what is due today and late, while Mugen is open. None when nothing is. A single item can have a time of its own.")
        }
        .settingAnchor(.morningReminder)
        .onAppear { settings = model.reminderSettings }
        if settings.isOn {
            LabeledContent("Time") {
                TimeOfDayPicker(title: "Time of the reminder", minute: settings.minute) {
                    save(ReminderSettings(isOn: true, minute: $0))
                }
            }
        }
    }

    private func save(_ new: ReminderSettings) {
        settings = new
        model.setReminderSettings(new)
    }
}
