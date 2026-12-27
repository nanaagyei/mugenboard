import OpenBoardCore
import XCTest
@testable import OpenBoard

final class PeopleTests: XCTestCase {
    @MainActor private func makeModel() throws -> (AppModel, Project, Lane, () -> Void) {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Website")
        let todo = try XCTUnwrap(store.lanes(projectId: project.id).first { $0.status == .todo })
        let suite = "Mugen-people-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        model.destination = .project(project.id)
        return (model, project, todo, { defaults.removePersistentDomain(forName: suite) })
    }

    @MainActor func testAssignToMeAsksForANameOnce() throws {
        let (model, project, todo, cleanup) = try makeModel()
        defer { cleanup() }
        XCTAssertTrue(model.addTask(titled: "First", in: todo))
        let task = try XCTUnwrap(model.tasks.first)
        XCTAssertFalse(model.showsPeople(inProject: project.id))

        model.assignToMe(task)
        XCTAssertEqual(model.taskWaitingForName?.id, task.id)
        XCTAssertNil(model.tasks.first?.assigneeId)

        model.taskWaitingForName = nil
        model.setName("Ama", thenAssign: task)
        XCTAssertNil(model.taskWaitingForName)
        let assigned = try XCTUnwrap(model.tasks.first)
        XCTAssertTrue(model.isMine(assigned))
        XCTAssertEqual(model.assignee(of: assigned)?.name, "Ama")
        XCTAssertTrue(model.showsPeople(inProject: project.id))
        XCTAssertEqual(model.history(of: assigned).first?.who, "Ama")
        XCTAssertTrue(HomeFilter(onlyMine: true).matches(assigned, blocked: [], mine: model.myMemberIDs))
        XCTAssertFalse(HomeFilter(onlyMine: true).matches(task, blocked: [], mine: model.myMemberIDs))
    }

    @MainActor func testABoardOfOnePersonsItemsAssignsNewOnes() throws {
        let (model, project, todo, cleanup) = try makeModel()
        defer { cleanup() }
        XCTAssertTrue(model.addPerson(named: "Ben", to: project))
        let ben = try XCTUnwrap(model.people(inProject: project.id).first)
        XCTAssertTrue(model.addTask(titled: "No one's", in: todo))

        model.personFilter = [ben.id]
        XCTAssertTrue(model.hasActiveFilters)
        XCTAssertTrue(model.visibleTasks(in: todo).isEmpty)
        XCTAssertTrue(model.addTask(titled: "Quick", in: todo))
        model.beginNewTask(in: todo)
        var draft = try XCTUnwrap(model.taskDraft)
        XCTAssertEqual(draft.assigneeID, ben.id)
        draft.title = "Sheet"
        XCTAssertTrue(model.create(draft))
        XCTAssertEqual(Set(model.visibleTasks(in: todo).map(\.title)), ["Quick", "Sheet"])

        model.personFilter = [""]
        XCTAssertEqual(model.visibleTasks(in: todo).map(\.title), ["No one's"])

        // Removed: their open items are unassigned, and the filter lets go of them.
        model.personFilter = [ben.id]
        model.removePerson(ben)
        XCTAssertTrue(model.personFilter.isEmpty)
        XCTAssertTrue(model.tasks.allSatisfy { $0.assigneeId == nil })
        XCTAssertTrue(model.people(inProject: project.id).isEmpty)
    }

    @MainActor func testTheSheetChangesWhoItIsAssignedTo() throws {
        let (model, project, todo, cleanup) = try makeModel()
        defer { cleanup() }
        XCTAssertTrue(model.addPerson(named: "Ben", to: project))
        let ben = try XCTUnwrap(model.people(inProject: project.id).first)
        XCTAssertTrue(model.addTask(titled: "Write", in: todo))
        var draft = TaskDraft(editing: try XCTUnwrap(model.tasks.first))
        draft.assigneeID = ben.id
        XCTAssertTrue(model.apply(draft))
        XCTAssertEqual(model.tasks.first?.assigneeId, ben.id)
        draft = TaskDraft(editing: try XCTUnwrap(model.tasks.first))
        draft.assigneeID = nil
        XCTAssertTrue(model.apply(draft))
        XCTAssertNil(model.tasks.first?.assigneeId)
    }
}
