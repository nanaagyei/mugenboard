import OpenBoardCore
import XCTest

final class DependencyTests: XCTestCase {
    func testMoveAndTidy() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Web")
        let lane = try XCTUnwrap(store.lanes(projectId: project.id).first)
        _ = try store.createTask(laneId: lane.id, title: "Build", atTop: false)
        func send(_ action: String) throws -> CanvasFrame {
            try store.dependencies(projectId: project.id, action: action, x: 0, y: 0, width: 800, height: 600)
        }
        let first = try XCTUnwrap(send("load").boxes.first)
        XCTAssertEqual(try send("move-right").boxes.first?.x, first.x + 20)
        XCTAssertEqual(try send("tidy").boxes.first?.x, first.x)
        XCTAssertTrue(try send("copy").text.contains("Build"))
    }
}
