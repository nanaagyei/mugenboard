import OpenBoardCore
import XCTest
@testable import OpenBoard

final class NewsTests: XCTestCase {
    private func entry(_ at: Date, task: String = "t", who: String = "Ben") -> NewsEntry {
        NewsEntry(taskId: task, name: "WEB-1", title: "", who: who, memberId: "", what: "finished it",
                  at: Int64(at.timeIntervalSince1970 * 1000), isHere: false)
    }

    @MainActor func testActivityIsListedByDay() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "UTC"))
        let now = try XCTUnwrap(calendar.date(from: DateComponents(year: 2027, month: 3, day: 1, hour: 1)))
        let hours = [0.0, 0.5, 2, 30]
        let days = ActivityDay.days(of: hours.map { entry(now.addingTimeInterval(-$0 * 3600)) }, now: now, calendar: calendar)
        XCTAssertEqual(days.map(\.entries.count), [2, 1, 1])
        XCTAssertEqual(days.prefix(2).map(\.title), ["Today", "Yesterday"])
        XCTAssertFalse(["Today", "Yesterday"].contains(days[2].title))
    }

    @MainActor func testEachChangedItemSaysWhoDidWhat() {
        let model = NewsModel()
        model.show(News(summary: "", entries: [entry(.now), entry(.now, who: "Kofi"), entry(.now, task: "u", who: "")], through: 1))
        XCTAssertEqual(model.told, ["t": "Ben finished it\nKofi finished it", "u": "Someone finished it"])
        XCTAssertEqual(model.news.entries[0].displayTitle, "A deleted item")
        model.show(NewsModel.nothing)
        XCTAssertTrue(model.told.isEmpty)
    }

    @MainActor func testAProjectOfOnesOwnHasNoActivityPage() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Website")
        let suite = "Mugen-news-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        model.destination = .project(project.id)
        XCTAssertFalse(model.hasActivity(project))
        model.showActivity(of: project)
        XCTAssertEqual(model.projectTab, .workItems)
        model.projectTab = .activity
        XCTAssertFalse(model.news.hasEarlier)
        model.destination = .home
        XCTAssertEqual(model.projectTab, .workItems)
    }
}
