import OpenBoardCore
import XCTest
@testable import OpenBoard

final class ReminderTests: XCTestCase {
    @MainActor func testAReminderIsSetFinishedAndPutOff() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Website")
        let suite = "Mugen-reminders-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        model.destination = .project(project.id)
        var task = try store.createTask(laneId: model.lanes[1].id, title: "Call the printer", atTop: false)
        XCTAssertFalse(model.canBeReminded(of: task))
        task.dueDate = "2026-01-01"
        task = try store.updateTask(task: task)
        model.reload()

        XCTAssertEqual(model.reminderSettings, ReminderSettings(isOn: false, minute: 540))
        model.setReminderSettings(ReminderSettings(isOn: true, minute: 480))
        XCTAssertEqual(model.reminderSettings, ReminderSettings(isOn: true, minute: 480))

        XCTAssertTrue(model.canBeReminded(of: task))
        model.setReminder(of: task, daysBefore: 0)
        XCTAssertEqual(model.reminder(of: task), TaskReminder(taskId: task.id, daysBefore: 0, minute: 540))
        model.setReminder(of: task, daysBefore: 0, minute: 1080)
        // Another day keeps the time.
        model.setReminder(of: task, daysBefore: 1)
        XCTAssertEqual(model.reminder(of: task), TaskReminder(taskId: task.id, daysBefore: 1, minute: 1080))
        model.setReminder(of: task, daysBefore: nil)
        XCTAssertNil(model.reminder(of: task))

        model.openReminder("")
        XCTAssertEqual(model.destination, .home)
        model.postponeReminded(task.id)
        let moved = try XCTUnwrap(try store.task(id: task.id)?.dueDate)
        XCTAssertGreaterThan(moved, Day.today)
        model.finishReminded(task.id)
        XCTAssertEqual(try store.task(id: task.id)?.status, .done)
        model.finishReminded("gone")
        XCTAssertNil(model.errorMessage)
    }
}
