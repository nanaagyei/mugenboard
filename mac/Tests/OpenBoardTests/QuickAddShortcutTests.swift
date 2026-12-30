import Carbon.HIToolbox
import OpenBoardCore
import XCTest
@testable import OpenBoard

/// How Quick Add opens, in Mugen and from any app.
final class QuickAddShortcutTests: XCTestCase {
    @MainActor private func makeModel() throws -> (AppModel, UserDefaults) {
        let store = try ProjectStore.open(path: ":memory:")
        _ = try store.createProject(name: "Website")
        let suite = "Mugen-quick-add-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        addTeardownBlock { UserDefaults.standard.removePersistentDomain(forName: suite) }
        return (AppModel(store: store, storePath: ":memory:", defaults: defaults), defaults)
    }

    @MainActor func testItIsFoundAndTheShortcutIsOffAtFirst() throws {
        let (model, defaults) = try makeModel()
        let command = try XCTUnwrap(PaletteCommand.available(in: model).first { $0.matches(["quick", "add"]) })
        command.run(model)
        XCTAssertNotNil(model.quickAdd)
        XCTAssertTrue(SettingEntry.matching("hotkey").contains { $0.id == SettingKey.quickAddShortcut })
        XCTAssertEqual(defaults.choice(SettingKey.quickAddShortcut, default: QuickAddShortcut.off), .off)
        model.useQuickAddShortcut()
        XCTAssertFalse(model.quickAddShortcut.isTaken)
    }

    @MainActor func testOneThingIsOpenAtATimeButTypedTextStaysWhenAnotherAppAsks() throws {
        let (model, _) = try makeModel()
        model.beginNewTask()
        XCTAssertNotNil(model.taskDraft)
        model.beginQuickAdd(fromAnyApp: true)
        XCTAssertNotNil(model.quickAdd)
        XCTAssertNotNil(model.taskDraft)
        XCTAssertTrue(model.isPresentingSomething)

        // What was typed stays when it's asked for again.
        model.quickAdd?.read("Fix it")
        model.beginQuickAdd()
        XCTAssertEqual(model.quickAdd?.line, "Fix it")

        model.quickAdd = nil
        model.beginQuickAdd()
        XCTAssertNil(model.taskDraft)
        model.isSearching = true
        XCTAssertNil(model.quickAdd)
    }

    @MainActor func testReturnAddsClosesAndShowsTheItem() throws {
        let (model, defaults) = try makeModel()
        model.destination = .project(try XCTUnwrap(model.projects.first).id)
        model.beginQuickAdd()
        model.quickAdd?.read("Write the header !high")
        model.addQuickItem()
        XCTAssertNil(model.quickAdd)
        XCTAssertEqual(model.tasks.map(\.title), ["Write the header"])

        defaults.set(NewTaskPosition.top.rawValue, forKey: SettingKey.newTaskPosition)
        model.beginQuickAdd()
        model.quickAdd?.read("First")
        model.addQuickItem()
        XCTAssertEqual(model.tasks.min { $0.sortOrder < $1.sortOrder }?.title, "First")

        // What can't be saved stays, and nothing shows in the main window.
        model.beginQuickAdd()
        model.quickAdd?.read("tomorrow")
        model.addQuickItem()
        XCTAssertNotNil(model.quickAdd?.problem)
        XCTAssertNil(model.errorMessage)
    }

    @MainActor func testMacOSKeepsItsOwnShortcuts() {
        let entry: (Bool, Int, Int) -> [String: Any] = { isOn, code, modifiers in
            ["kHISymbolicHotKeyEnabled": isOn, "kHISymbolicHotKeyCode": code, "kHISymbolicHotKeyModifiers": modifiers]
        }
        let keys = ShortcutKeys(code: kVK_Space, modifiers: cmdKey | shiftKey)
        XCTAssertTrue(GlobalShortcut.isUsed(keys, by: [entry(true, kVK_Space, cmdKey | shiftKey)]))
        XCTAssertFalse(GlobalShortcut.isUsed(keys, by: [entry(false, kVK_Space, cmdKey | shiftKey)]))
        XCTAssertFalse(GlobalShortcut.isUsed(keys, by: [entry(true, kVK_Space, cmdKey), entry(true, kVK_ANSI_N, cmdKey | shiftKey), [:]]))
        XCTAssertNil(QuickAddShortcut.off.keys)
    }

    @MainActor func testACombinationThatIsTakenIsSaid() throws {
        let first = GlobalShortcut(), second = GlobalShortcut()
        defer { first.use(.off); second.use(.off) }
        first.use(.shiftOptionSpace)
        try XCTSkipIf(first.isTaken, "Another program on this Mac uses it.")
        second.use(.shiftOptionSpace)
        XCTAssertTrue(second.isTaken)
        second.use(.off)
        XCTAssertFalse(second.isTaken)
        // Asked again once it's free.
        first.use(.off)
        second.use(.shiftOptionSpace)
        XCTAssertFalse(second.isTaken)
    }
}
