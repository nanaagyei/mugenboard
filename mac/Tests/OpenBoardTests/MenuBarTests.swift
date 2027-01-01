import AppKit
import OpenBoardCore
import ServiceManagement
import XCTest
@testable import OpenBoard

/// The menu bar item, and opening Mugen at login.
final class MenuBarTests: XCTestCase {
    @MainActor private func makeModel() throws -> AppModel {
        let suite = "Mugen-menu-bar-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        SettingKey.registerDefaults(in: defaults)
        addTeardownBlock { UserDefaults.standard.removePersistentDomain(forName: suite) }
        return AppModel(store: try ProjectStore.open(path: ":memory:"), storePath: ":memory:", defaults: defaults)
    }

    @MainActor @discardableResult
    private func add(_ title: String, _ project: Project, due: Int?, _ priority: Priority = .noPriority, in model: AppModel) throws -> TaskItem {
        let lane = try XCTUnwrap(try model.store.lanes(projectId: project.id).first { $0.status == .todo })
        var task = try model.store.createTask(laneId: lane.id, title: title, atTop: false)
        task.dueDate = due.map { Day.string(daysFromToday: $0) }
        task.priority = priority
        return try model.store.updateTask(task: task)
    }

    /// The item doesn't keep the model alive: in Mugen the app does.
    @MainActor private func menu(of model: AppModel) -> NSMenu {
        let menu = NSMenu()
        withExtendedLifetime(model) { MenuBarItem(model: model).menuNeedsUpdate(menu) }
        return menu
    }

    @MainActor func testTheMenuHasWhatIsLateAndDueTodayInEveryProject() throws {
        let model = try makeModel()
        let web = try model.store.createProject(name: "Web"), app = try model.store.createProject(name: "App")
        try add("Low today", web, due: 0, .low, in: model)
        try add("Urgent today", app, due: 0, .urgent, in: model)
        try add("Yesterday", web, due: -1, in: model)
        try add("Last week", app, due: -7, in: model)
        try add("Tomorrow", web, due: 1, in: model)
        try add("Some day", web, due: nil, in: model)
        let done = try add("Finished", web, due: 0, in: model)
        try model.store.setTaskStatus(id: done.id, status: .done)
        model.reload()
        for page in [Destination.home, .project(web.id)] {
            model.destination = page
            let menu = MenuBarToday(model)
            XCTAssertEqual(menu.late.map(\.title), ["Last week", "Yesterday"])
            XCTAssertEqual(menu.today.map(\.title), ["Urgent today", "Low today"])
            XCTAssertEqual(menu.more, 0)
        }
    }

    @MainActor func testWhatIsAssignedToSomeoneElseStaysOut() throws {
        let model = try makeModel()
        let project = try model.store.createProject(name: "Web")
        let ben = try model.store.addMember(projectId: project.id, name: "Ben")
        try model.store.setAssignee(taskId: try add("For Ben", project, due: 0, in: model).id, memberId: ben.id)
        try add("For nobody", project, due: 0, in: model)
        model.reload()
        XCTAssertEqual(MenuBarToday(model).today.map(\.title), ["For nobody"])
    }

    @MainActor func testALongListSaysHowManyMoreThereAre() throws {
        let model = try makeModel()
        let project = try model.store.createProject(name: "Web")
        for number in 0..<7 { try add("Late \(number)", project, due: -1, in: model) }
        for number in 0..<6 { try add("Today \(number)", project, due: 0, in: model) }
        model.reload()
        let today = MenuBarToday(model)
        XCTAssertEqual([today.late.count, today.today.count, today.more], [7, 3, 3])

        let menu = self.menu(of: model)
        let titles = menu.items.map(\.title)
        XCTAssertEqual(titles.first, "Late")
        XCTAssertTrue(titles.contains("3 more…"))
        XCTAssertEqual(titles.filter { !$0.isEmpty }.suffix(3), ["Quick Add…", "Open Mugen", "Quit Mugen"])
    }

    @MainActor func testAnEmptyDayIsSaid() throws {
        let menu = self.menu(of: try makeModel())
        XCTAssertEqual(menu.items.first?.title, "Nothing due today")
        XCTAssertNil(menu.items.first?.action)
    }

    @MainActor func testATitleFitsOnOneLine() {
        XCTAssertEqual(MenuBarToday.text("WEB-1", "One\r\ntwo\tthree"), "WEB-1  One two three")
        XCTAssertEqual(MenuBarToday.text("WEB-1", "  "), "WEB-1  Untitled")
        let most = MenuBarToday.longestTitle
        XCTAssertEqual(MenuBarToday.text("WEB-1", String(repeating: "é", count: most)), "WEB-1  " + String(repeating: "é", count: most))
        // Never cut inside a character.
        let start = String(repeating: "a", count: most - 2) + "👨‍👩‍👧"
        XCTAssertEqual(MenuBarToday.text("WEB-1", start + "bcd"), "WEB-1  \(start)…")
    }

    @MainActor func testBothAreOffAndClosingQuitsUntilThePersonTurnsThemOn() throws {
        let model = try makeModel()
        XCTAssertFalse(model.defaults.bool(forKey: SettingKey.menuBarItem))
        let item = MenuBarItem(model: model)
        model.menuBarItem = item
        item.refresh()
        XCTAssertFalse(item.isShown)
        XCTAssertFalse(model.staysInMenuBar())
        XCTAssertEqual(LoginStart.state(of: MemoryLoginEntry()), .off)
        XCTAssertEqual(SettingEntry.matching("menu bar").first?.id, SettingEntry.menuBarItem.id)
        XCTAssertEqual(SettingEntry.matching("login").first?.id, SettingEntry.startsAtLogin.id)
    }

    @MainActor func testLoginFollowsWhatMacOSSays() throws {
        XCTAssertEqual(LoginStart.state(of: MemoryLoginEntry(.notFound)), .off)
        XCTAssertEqual(LoginStart.state(of: MemoryLoginEntry(.requiresApproval)), .turnedOff)
        let entry = MemoryLoginEntry()
        try LoginStart.turn(true, entry)
        XCTAssertEqual(LoginStart.state(of: entry), .on)
        try LoginStart.turn(false, entry)
        XCTAssertEqual(LoginStart.state(of: entry), .off)
        // Turned off in System Settings, only the person can turn it on there. Asking again changes nothing.
        let refused = MemoryLoginEntry(.requiresApproval)
        try LoginStart.turn(true, refused)
        XCTAssertEqual(refused.status, .requiresApproval)
    }

    @MainActor func testOnlyALoginStartsItOutOfSight() {
        func event(_ id: Int, _ reason: Int?) -> NSAppleEventDescriptor {
            let event = NSAppleEventDescriptor(
                eventClass: AEEventClass(kCoreEventClass), eventID: AEEventID(id), targetDescriptor: nil,
                returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID)
            )
            if let reason { event.setParam(NSAppleEventDescriptor(enumCode: OSType(reason)), forKeyword: AEKeyword(keyAEPropData)) }
            return event
        }
        XCTAssertTrue(LoginStart.isLogin(event(Int(kAEOpenApplication), Int(keyAELaunchedAsLogInItem))))
        XCTAssertFalse(LoginStart.isLogin(event(Int(kAEOpenApplication), nil)))
        XCTAssertFalse(LoginStart.isLogin(event(Int(kAEReopenApplication), Int(keyAELaunchedAsLogInItem))))
        XCTAssertFalse(LoginStart.isLogin(nil))
    }
}
