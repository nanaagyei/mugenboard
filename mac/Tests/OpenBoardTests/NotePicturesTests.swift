import AppKit
import OpenBoardCore
import SwiftUI
import XCTest
@testable import OpenBoard

final class NotePicturesTests: XCTestCase {
    /// A text view keeps its coordinator weakly.
    @MainActor private static var coordinators: [MarkdownEditor.Coordinator] = []

    /// An editor of its own in a window, 400 pt wide.
    @MainActor private func makeEditor(_ text: String) throws -> (MarkdownTextView, NSWindow) {
        let coordinator = MarkdownEditor(text: .constant(text)).makeCoordinator()
        let view = coordinator.makeView()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 600), styleMask: [.titled], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        view.frame = NSRect(x: 0, y: 0, width: 400, height: 600)
        window.contentView?.addSubview(view)
        Self.coordinators.append(coordinator)
        coordinator.restyle()
        try XCTUnwrap(view.layoutManager).ensureLayout(for: XCTUnwrap(view.textContainer))
        return (view, window)
    }

    @MainActor private func top(of words: String, in view: MarkdownTextView) throws -> CGFloat {
        let layout = try XCTUnwrap(view.layoutManager)
        let place = (view.string as NSString).range(of: words)
        return layout.lineFragmentRect(forGlyphAt: layout.glyphIndexForCharacter(at: place.location), effectiveRange: nil).minY
            + view.textContainerOrigin.y
    }

    private let notes = "Before\n\n```mermaid\nflowchart LR\n  A[One] --> B[Two]\n```\n\nAfter"

    @MainActor func testADiagramStandsInPlaceOfItsTextUntilTheCaretIsInIt() throws {
        let (view, window) = try makeEditor(notes)
        let folded = try XCTUnwrap(view.pictures.first)
        XCTAssertFalse(folded.isBelow)
        let frame = view.frame(of: folded)
        XCTAssertGreaterThan(frame.minY, try top(of: "Before", in: view))
        XCTAssertLessThanOrEqual(frame.maxY, try top(of: "After", in: view))

        XCTAssertTrue(window.makeFirstResponder(view))
        view.setSelectedRange((view.string as NSString).range(of: "A[One]"))
        let edited = try XCTUnwrap(view.pictures.first)
        XCTAssertTrue(edited.isBelow)
        XCTAssertGreaterThan(view.frame(of: edited).minY, try top(of: "A[One]", in: view))
        XCTAssertLessThanOrEqual(view.frame(of: edited).maxY, try top(of: "After", in: view))
    }

    @MainActor func testAPictureOnTheLastLineHasRoom() throws {
        let (view, window) = try makeEditor("| a | b |\n| - | - |\n| 1 | 2 |")
        XCTAssertTrue(window.makeFirstResponder(view))
        view.setSelectedRange(NSRange(location: 2, length: 0))
        view.setFrameSize(NSSize(width: 400, height: 10))
        let table = try XCTUnwrap(view.pictures.first)
        XCTAssertTrue(table.isBelow)
        XCTAssertGreaterThanOrEqual(view.frame.height, view.frame(of: table).maxY)
    }

    @MainActor func testInsertPutsASnippetOnLinesOfItsOwn() throws {
        let (view, _) = try makeEditor("Intro")
        view.setSelectedRange(NSRange(location: 5, length: 0))
        view.insert(.codeBlock)
        XCTAssertEqual(view.string, "Intro\n```\n\n```")
        XCTAssertEqual(view.selectedRange().location, 10)
        for snippet in NoteSnippet.all { view.insert(snippet) }
    }
}
