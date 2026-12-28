import OpenBoardCore
import XCTest
@testable import OpenBoard

final class InboxTests: XCTestCase {
    private func entry(_ who: String, _ short: String = "") -> InboxEntry {
        InboxEntry(id: 1, reason: .answer, what: "answered", who: who, memberId: "", projectId: "p", taskId: "t", name: "WEB-1",
                   title: "Launch", text: short, short: short, commentId: "", at: 0, unread: true)
    }

    @MainActor func testManyAtOnceAreToldAsANumber() {
        XCTAssertEqual(InboxNotice.notices(for: [entry("Ben", "Yes"), entry("Kofi")]), [
            InboxNotice(title: "Ben answered", body: "WEB-1 Launch\nYes", taskID: "t"),
            InboxNotice(title: "Kofi answered", body: "WEB-1 Launch", taskID: "t"),
        ])
        XCTAssertEqual(InboxNotice.notices(for: [entry("Kofi"), entry("Ben"), entry("Kofi"), entry("Ben")]), [
            InboxNotice(title: "4 new in your Inbox", body: "From Ben, Kofi", taskID: ""),
        ])
    }

    @MainActor func testACommentIsWrittenEditedAndDeleted() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Website")
        let suite = "Mugen-inbox-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        model.destination = .project(project.id)
        let task = try store.createTask(laneId: model.lanes[1].id, title: "Launch", atTop: false)
        let ben = try store.addMember(projectId: project.id, name: "Ben")
        model.reload()
        XCTAssertFalse(model.hasInbox)
        model.showInbox()
        XCTAssertNotEqual(model.destination, .inbox)

        XCTAssertEqual(model.mentionChoices(in: project.id, before: "Ask @b").people.map(\.id), [ben.id])
        XCTAssertTrue(model.mentionChoices(in: project.id, before: "Ask b").people.isEmpty)
        model.inbox.drafts[task.id] = CommentDraft(text: "Ask @Ben")
        model.sendComment(on: task.id)
        XCTAssertNil(model.inbox.drafts[task.id])
        let comment = try XCTUnwrap(model.comments(on: task.id).first)
        XCTAssertEqual(comment.mentions, ["@Ben"])

        model.inbox.drafts[task.id] = CommentDraft(text: " ", editing: comment.id)
        model.sendComment(on: task.id)
        XCTAssertEqual(model.comments(on: task.id).first?.text, "Ask @Ben")
        model.inbox.drafts[task.id] = CommentDraft(text: "Never mind", editing: comment.id)
        model.deleteComment(comment)
        XCTAssertNil(model.inbox.drafts[task.id])
        XCTAssertTrue(model.comments(on: task.id).isEmpty)
    }
}
