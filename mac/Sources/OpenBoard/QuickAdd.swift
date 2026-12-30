import Foundation
import Observation
import OpenBoardCore

extension QuickPiece: Identifiable {
    public var id: UInt32 { start }

    var isUnknown: Bool { kind.hasPrefix("unknown") }
    var isChip: Bool { kind != "title" && !isUnknown }

    var label: String {
        switch kind {
        case "project": "Project \(value)"
        case "priority": "Priority \(value)"
        case "label": "Label \(value)"
        case "due": "Due \(Day.label(for: value))"
        default: value
        }
    }
}

/// One line that becomes a work item. The core reads it; this keeps the words that were turned back into
/// text, and says what Return will do. Places in the line are UTF-8 offsets, as the core counts, and words
/// are compared as bytes: Swift finds "é" equal however it's written, and the offsets after it differ.
@Observable
final class QuickAdd {
    private(set) var line = ""
    private(set) var draft: QuickLine?
    private(set) var problem: String?
    @ObservationIgnored private let store: ProjectStore
    @ObservationIgnored private var kept: [(start: Int, word: [UInt8])] = []

    /// Asked for with the shortcut from any app, not in Mugen.
    let isFromAnyApp: Bool

    init(store: ProjectStore, isFromAnyApp: Bool = false) {
        self.store = store
        self.isFromAnyApp = isFromAnyApp
        read("")
    }

    func read(_ line: String) {
        self.line = line
        let bytes = Array(line.utf8)
        // A word that moved or changed is a new word.
        kept.removeAll { !Self.isWord($0.word, at: $0.start, in: bytes) }
        problem = nil
        do {
            draft = try store.readQuickLine(line: line, literal: literal)
        } catch {
            draft = nil
            problem = error.userMessage
        }
    }

    var chips: [QuickPiece] { draft?.pieces.filter(\.isChip) ?? [] }

    /// Turns a chip back into a word of the title.
    func keep(_ piece: QuickPiece) {
        kept.append((Int(piece.start), bytes(of: piece)))
        read(line)
    }

    func word(_ piece: QuickPiece) -> String { String(decoding: bytes(of: piece), as: UTF8.self) }

    var hint: String {
        if let problem { return problem }
        guard let draft else { return "" }
        if let key = draft.project { return "Return adds to \(key) · To Do" }
        return draft.keys.isEmpty ? "Create a project first." : "Choose a project with #KEY (\(draft.keys.joined(separator: ", ")))"
    }

    var unrecognized: String? {
        let words = draft?.pieces.filter(\.isUnknown).map(\.value) ?? []
        return words.isEmpty ? nil : "Unrecognized, kept in title: \(words.joined(separator: " "))"
    }

    /// Saves what is shown. When it can't, `hint` says why and the line stays.
    func add(onTop: Bool) -> Bool {
        guard let draft else { return false }
        do {
            _ = try store.addQuickLine(line: line, day: draft.day, literal: literal, top: onTop)
            return true
        } catch {
            problem = error.userMessage
            return false
        }
    }

    private var literal: [UInt32] { kept.map { UInt32($0.start) } }

    private func bytes(of piece: QuickPiece) -> [UInt8] {
        Array(line.utf8.dropFirst(Int(piece.start)).prefix(Int(piece.end - piece.start)))
    }

    private static func isWord(_ word: [UInt8], at start: Int, in line: [UInt8]) -> Bool {
        let rest = line.dropFirst(start)
        guard rest.starts(with: word) else { return false }
        let next = String(decoding: rest.dropFirst(word.count).prefix(4), as: UTF8.self).unicodeScalars.first
        return next?.properties.isWhitespace ?? true
    }
}
