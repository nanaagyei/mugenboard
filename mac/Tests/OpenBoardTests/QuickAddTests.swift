import OpenBoardCore
import XCTest
@testable import OpenBoard

/// What Quick Add shows and keeps of a line. The core reads it, and tests how in `quick.rs`.
final class QuickAddTests: XCTestCase {
    @MainActor private func board() throws -> ProjectStore {
        let store = try ProjectStore.open(path: ":memory:")
        for (name, key) in [("Website", "WEB"), ("Mobile", "APP")] {
            var project = try store.createProject(name: name)
            project.key = key
            _ = try store.updateProject(project: project)
            _ = try store.createLabel(projectId: project.id, name: "Bug", color: "red")
        }
        return store
    }

    @MainActor private func words(_ quick: QuickAdd) -> [String] { quick.chips.map(quick.word) }

    @MainActor private func keep(_ word: String, in quick: QuickAdd) throws {
        quick.keep(try XCTUnwrap(quick.chips.first { quick.word($0) == word }))
    }

    @MainActor func testAChipAfterAnEmojiTurnsBackIntoText() throws {
        let quick = QuickAdd(store: try board())
        quick.read("🧑‍💻 Café #WEB !high tomorrow *Bug *foo")
        XCTAssertEqual(words(quick), ["#WEB", "!high", "tomorrow", "*Bug"])
        XCTAssertEqual(quick.chips.map(\.label), ["Project WEB", "Priority high", "Due Tomorrow", "Label Bug"])
        XCTAssertEqual(quick.hint, "Return adds to WEB · To Do")
        XCTAssertEqual(quick.unrecognized, "Unrecognized, kept in title: *foo")

        try keep("tomorrow", in: quick)
        try keep("!high", in: quick)
        XCTAssertEqual(words(quick), ["#WEB", "*Bug"])
        XCTAssertEqual(quick.draft?.title, "🧑‍💻 Café !high tomorrow *foo")

        // Typing on keeps them; changing a word, or what is before it, reads it again.
        quick.read(quick.line + " é")
        XCTAssertEqual(words(quick), ["#WEB", "*Bug"])
        quick.read(quick.line.replacingOccurrences(of: "tomorrow", with: "today"))
        XCTAssertEqual(words(quick), ["#WEB", "today", "*Bug"])
        quick.read("A " + quick.line)
        XCTAssertTrue(words(quick).contains("!high"))
    }

    /// Swift finds "é" and "e" with an accent after it equal, but they aren't equally long in the core.
    @MainActor func testAnAccentWrittenTheOtherWayIsReadAgain() throws {
        let quick = QuickAdd(store: try board())
        quick.read("Caf\u{E9} today #WEB")
        try keep("today", in: quick)
        XCTAssertEqual(words(quick), ["#WEB"])
        quick.read("Cafe\u{301} today #WEB")
        XCTAssertEqual(words(quick), ["today", "#WEB"])
    }

    @MainActor func testAKeptWordThatGrowsIsANewWord() throws {
        let quick = QuickAdd(store: try board())
        quick.read("Fix fri #WEB")
        try keep("fri", in: quick)
        quick.read("Fix friday #WEB")
        XCTAssertEqual(words(quick), ["friday", "#WEB"])
    }

    @MainActor func testAddingSavesWhatIsShown() throws {
        let store = try board()
        let quick = QuickAdd(store: store)
        quick.read("Fix it #APP !high tomorrow")
        try keep("tomorrow", in: quick)
        XCTAssertTrue(quick.add(onTop: false))
        quick.read("First #APP")
        XCTAssertTrue(quick.add(onTop: true))

        let project = try XCTUnwrap(try store.projects(includeArchived: false).first { $0.key == "APP" })
        let tasks = try store.tasks(projectId: project.id).sorted { $0.sortOrder < $1.sortOrder }
        XCTAssertEqual(tasks.map(\.title), ["First", "Fix it tomorrow"])
        XCTAssertEqual(tasks[1].priority, .high)
        XCTAssertNil(tasks[1].dueDate)
        XCTAssertEqual(tasks[1].status, .todo)
        XCTAssertTrue(try store.taskHistory(taskId: tasks[1].id).allSatisfy { $0.actor.isEmpty })
    }

    @MainActor func testWhatCannotBeSavedSaysWhyAndStays() throws {
        let quick = QuickAdd(store: try ProjectStore.open(path: ":memory:"))
        XCTAssertFalse(quick.add(onTop: false))
        quick.read("Fix it")
        XCTAssertEqual(quick.hint, "Create a project first.")
        XCTAssertFalse(quick.add(onTop: false))

        let several = QuickAdd(store: try board())
        several.read("")
        XCTAssertNil(several.unrecognized)
        XCTAssertEqual(several.hint, "Choose a project with #KEY (WEB, APP)")
        several.read("tomorrow #WEB")
        XCTAssertFalse(several.add(onTop: false))
        XCTAssertEqual(several.hint, try XCTUnwrap(several.problem))
        XCTAssertEqual(several.line, "tomorrow #WEB")
        // Typing on takes the problem away.
        several.read("Call tomorrow #WEB")
        XCTAssertNil(several.problem)
    }
}
