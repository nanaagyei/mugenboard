import OpenBoardCore
import XCTest
@testable import OpenBoard

final class UpdateTests: XCTestCase {
    @MainActor func testTheSidebarAsksThenTellsAboutTheNewVersion() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let suite = "Mugen-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        func show(_ permission: UpdatePermission, current: String = "0.3.0", new: NewVersion? = nil) {
            model.update = UpdateState(current: current, permission: permission, newVersion: new, checkedAt: 0)
        }
        var new = NewVersion(version: "0.4.0", notes: "", page: "", isHidden: false)

        show(.notAsked)
        XCTAssertTrue(model.asksAboutUpdates)
        show(.notAsked, current: "")
        XCTAssertFalse(model.asksAboutUpdates, "a build from source has nothing to compare")
        show(.yes, new: new)
        XCTAssertFalse(model.asksAboutUpdates)
        XCTAssertEqual(model.newVersion?.version, "0.4.0")
        new.isHidden = true
        show(.yes, new: new)
        XCTAssertNil(model.newVersion)

        model.allowUpdateChecks(false)
        XCTAssertEqual(try store.updateState().permission, .no)
    }
}
