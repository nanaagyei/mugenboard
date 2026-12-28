import Foundation
import Observation
import OpenBoardCore

extension Comment {
    var date: Date { Date(timeIntervalSince1970: Double(createdAt) / 1000) }
}

extension InboxEntry {
    var date: Date { Date(timeIntervalSince1970: Double(at) / 1000) }
    /// "Ben mentioned you".
    var line: String { "\(who) \(what)" }
    var about: String { "\(name) \(title)" }
}

/// One notification. Without an item it opens the Inbox.
struct InboxNotice: Equatable {
    /// More than this many at once are told as a number.
    private static let most = 3
    var title: String
    var body: String
    var taskID: String

    static func notices(for entries: [InboxEntry]) -> [InboxNotice] {
        if entries.count > most {
            let who = Set(entries.map(\.who)).sorted().joined(separator: ", ")
            return [InboxNotice(title: "\(entries.count) new in your Inbox", body: "From \(who)", taskID: "")]
        }
        return entries.map { entry in
            InboxNotice(title: entry.line, body: entry.short.isEmpty ? entry.about : "\(entry.about)\n\(entry.short)", taskID: entry.taskId)
        }
    }
}

/// What is typed below an item and not sent yet, and the comment it changes, if any.
struct CommentDraft: Equatable {
    var text = ""
    var editing: String?
}

/// What others did that is for the person here, in every project, and the comments they are writing.
/// The core decides what is in it and remembers what was read; `AppModel+Inbox.swift` is what a person does.
@Observable
final class InboxModel {
    static let nothing = Inbox(entries: [], unread: 0, through: 0)
    private(set) var inbox = InboxModel.nothing
    /// By work item, so they are still there after looking elsewhere.
    var drafts: [String: CommentDraft] = [:]
    /// The Inbox opened an item for its comments; the task panel takes this back.
    var isAskedForComments = false
    /// Whether the person has Mugen in front of them. What arrives about the open item is only read then,
    /// and only otherwise worth a notification.
    @ObservationIgnored var isInFront = true
    /// Shows notifications. Tests and pictures have none.
    @ObservationIgnored var tell: ([InboxNotice]) -> Void = { _ in }

    func show(_ inbox: Inbox) {
        // The sidebar reads this, so set it only when it changed.
        if inbox != self.inbox { self.inbox = inbox }
    }

    func hasUnread(on taskID: String) -> Bool {
        inbox.entries.contains { $0.unread && $0.taskId == taskID }
    }

    #if TEST_TOOLS
    /// Snapshot runs show entries and comments made up here, since nobody else is there to write them.
    var isPretending = false
    var pretendedComments: [String: [Comment]] = [:]
    #else
    let isPretending = false
    #endif
}
