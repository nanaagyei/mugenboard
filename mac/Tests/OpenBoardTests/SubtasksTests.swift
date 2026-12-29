import OpenBoardCore
import XCTest
@testable import OpenBoard

final class SubtasksTests: XCTestCase {
    @MainActor private func makeModel() throws -> (AppModel, ProjectStore, Lane, () -> Void) {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Subtasks Test")
        let suite = "Mugen-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        model.destination = .project(project.id)
        let todo = try XCTUnwrap(model.lanes(forProject: project.id).first { $0.status == .todo })
        return (model, store, todo, { defaults.removePersistentDomain(forName: suite) })
    }

    @MainActor func testAddingAndCounting() throws {
        let (model, store, todo, cleanup) = try makeModel()
        defer { cleanup() }
        let parent = try store.createTask(laneId: todo.id, title: "Checkout", atTop: false)
        model.reloadTasks()
        XCTAssertNil(model.subtaskCounts[parent.id])

        XCTAssertFalse(model.addSubtask(to: parent, title: "  "))
        XCTAssertTrue(model.addSubtask(to: parent, title: " Design "))
        XCTAssertTrue(model.addSubtask(to: parent, title: "Tests"))
        let subtasks = model.subtasks(of: parent)
        XCTAssertEqual(subtasks.map(\.title), ["Design", "Tests"])
        XCTAssertEqual(subtasks.map(\.laneId), [todo.id, todo.id])
        XCTAssertEqual(model.parent(of: subtasks[0])?.id, parent.id)
        XCTAssertEqual(model.subtaskCounts[parent.id], SubtaskCount(done: 0, total: 2))

        model.setStatus(.done, of: subtasks[0])
        XCTAssertEqual(model.subtaskCounts[parent.id], SubtaskCount(done: 1, total: 2))

        model.archiveTask(subtasks[1])
        XCTAssertEqual(model.subtaskCounts[parent.id], SubtaskCount(done: 1, total: 1))
        model.archiveTask(parent)
        XCTAssertEqual(model.parent(of: subtasks[0])?.id, parent.id)
    }

    @MainActor func testSettingAParent() throws {
        let (model, store, todo, cleanup) = try makeModel()
        defer { cleanup() }
        let top = try store.createTask(laneId: todo.id, title: "Top", atTop: false)
        let other = try store.createTask(laneId: todo.id, title: "Other", atTop: false)
        model.reloadTasks()
        XCTAssertTrue(model.addSubtask(to: top, title: "Middle"))
        let middle = try XCTUnwrap(model.subtasks(of: top).first)
        XCTAssertTrue(model.addSubtask(to: middle, title: "Bottom"))
        let bottom = try XCTUnwrap(model.subtasks(of: middle).first)
        XCTAssertEqual(model.family(of: top), [top.id, middle.id, bottom.id])
        XCTAssertEqual(model.family(of: other), [other.id])

        // A circle is refused, and said.
        XCTAssertFalse(model.setParent(of: top, to: bottom.id))
        XCTAssertNotNil(model.errorMessage)
        XCTAssertNil(model.findTask(byID: top.id)?.parentId)

        XCTAssertTrue(model.setParent(of: middle, to: other.id))
        XCTAssertEqual(model.subtasks(of: other).map(\.id), [middle.id])
        XCTAssertTrue(model.setParent(of: try XCTUnwrap(model.findTask(byID: middle.id)), to: nil))
        XCTAssertTrue(model.subtasks(of: other).isEmpty)
    }

    @MainActor func testTheLinkSheetOpensAtPartOfOnlyWhenAsked() throws {
        let (model, store, todo, cleanup) = try makeModel()
        defer { cleanup() }
        let task = try store.createTask(laneId: todo.id, title: "Task", atTop: false)
        model.reloadTasks()
        model.chooseParent(of: task)
        XCTAssertTrue(model.isChoosingParent)
        XCTAssertEqual(model.taskAddingLink?.id, task.id)
        model.taskAddingLink = nil
        XCTAssertFalse(model.isChoosingParent)
    }
}
