import OpenBoardCore
import XCTest
@testable import OpenBoard

final class SavedViewTests: XCTestCase {
    @MainActor func testSavingOpeningAndDeletingViews() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Views Test")
        let suite = "Mugen-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        model.destination = .project(project.id)
        let todo = try XCTUnwrap(model.lanes.first { $0.status == .todo })
        _ = try store.createTask(laneId: todo.id, title: "Write the header", atTop: false)
        let footer = try store.createTask(laneId: todo.id, title: "Write the footer", atTop: false)
        let label = try store.createLabel(projectId: project.id, name: "Bug", color: "red")
        model.reload()

        XCTAssertFalse(model.canSaveView)
        model.filter.words = "footer"
        XCTAssertEqual(model.visibleTasks(in: todo).map(\.id), [footer.id])
        model.beginSavingView()
        var draft = try XCTUnwrap(model.viewBeingSaved)
        XCTAssertNotNil(draft.everywhere)
        draft.view.name = "Footer"
        XCTAssertTrue(model.save(draft))
        XCTAssertEqual(model.openView?.name, "Footer")

        // Leaving clears the filter, and the view brings it back.
        model.destination = .home
        XCTAssertFalse(model.hasActiveFilters)
        model.show(try XCTUnwrap(model.views(forProject: project.id).first))
        XCTAssertEqual(model.visibleTasks(in: todo).map(\.id), [footer.id])

        // A taken name is refused.
        XCTAssertFalse(model.save(draft))
        XCTAssertNotNil(model.errorMessage)
        model.errorMessage = nil

        draft.isForAll = true
        XCTAssertTrue(model.save(draft))
        let everywhere = try XCTUnwrap(model.openView)
        XCTAssertEqual(model.destination, .view(everywhere.id))
        model.delete(everywhere)
        XCTAssertEqual(model.destination, .home)

        // A label belongs to one project, and a view whose label is gone shows nothing rather than everything.
        model.destination = .project(project.id)
        model.labelFilter = [label.id]
        model.beginSavingView()
        var labeled = try XCTUnwrap(model.viewBeingSaved)
        XCTAssertNil(labeled.everywhere)
        labeled.view.name = "Bugs"
        XCTAssertTrue(model.save(labeled))
        try store.deleteLabel(id: label.id)
        model.reload()
        XCTAssertEqual(model.openView?.isPartial, true)
        XCTAssertTrue(model.visibleTasks(in: todo).isEmpty)
    }
}
