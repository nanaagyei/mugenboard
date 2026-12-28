import Foundation
import Observation
import OpenBoardCore

extension NewsEntry {
    var date: Date { Date(timeIntervalSince1970: Double(at) / 1000) }
    var displayTitle: String { title.isEmpty ? "A deleted item" : title }
    /// "Ben finished it and changed the notes".
    var line: String { "\(who.isEmpty ? "Someone" : who) \(what)" }
}

/// One day of a project's activity.
struct ActivityDay: Identifiable, Equatable {
    let id: Date
    let title: String
    let entries: [NewsEntry]

    /// Entries come newest first, and so do the days.
    static func days(of entries: [NewsEntry], now: Date = .now, calendar: Calendar = .current) -> [ActivityDay] {
        let byDay = Dictionary(grouping: entries) { calendar.startOfDay(for: $0.date) }
        return byDay.keys.sorted(by: >).map { day in
            ActivityDay(id: day, title: title(of: day, now: now, calendar: calendar), entries: byDay[day] ?? [])
        }
    }

    static func title(of day: Date, now: Date, calendar: Calendar = .current) -> String {
        if calendar.isDate(day, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(day, inSameDayAs: yesterday) {
            return "Yesterday"
        }
        return day.formatted(date: .complete, time: .omitted)
    }
}

/// What others changed in the open project since the person here last looked, and its activity. The core
/// finds the words and remembers what was looked at; `AppModel+News.swift` is what a person does.
@Observable
final class NewsModel {
    /// How many changes the Activity page reads at a time.
    static let part: UInt32 = 200
    private(set) var news = NewsModel.nothing
    /// What to say on each changed item, a line for each person.
    private(set) var told: [String: String] = [:]
    private(set) var activity: [NewsEntry] = []
    private(set) var hasEarlier = false
    /// Whose changes the Activity page shows, by member id. Nothing for everyone's.
    var person: String?
    var limit = NewsModel.part

    static let nothing = News(summary: "", entries: [], through: 0)

    func show(_ news: News) {
        // Cards read these, so set them only when they changed.
        guard news != self.news else { return }
        self.news = news
        told = Dictionary(grouping: news.entries, by: \.taskId).mapValues { $0.map(\.line).joined(separator: "\n") }
    }

    func show(_ activity: Activity?) {
        let entries = activity?.entries ?? []
        if entries != self.activity { self.activity = entries }
        hasEarlier = activity?.before != nil
    }

    func startOver() {
        person = nil
        limit = Self.part
    }

    #if TEST_TOOLS
    /// Snapshot runs show changes made up here, since nobody else is there to make them.
    var isPretending = false
    #else
    let isPretending = false
    #endif
}
