#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// Quick Add in snapshot runs, typed into like a person would. Saves `quick-add-*.png`, and the `QUICKADD`
/// lines say whether ⌃⌘N opens it, a chip turns back into text, Return adds, and Esc closes.
extension SnapshotRunner {
    static func captureQuickAdd(model: AppModel, output: URL) async {
        guard let project = model.projects.first else { return }
        model.destination = .project(project.id)
        let panel = { NSApp.windows.compactMap { $0 as? QuickAddPanel }.first(where: \.isVisible) }
        func send(_ characters: String, code: UInt16 = 0) {
            guard let panel = panel() else { return }
            for character in characters {
                guard let event = NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: panel.windowNumber, context: nil, characters: String(character),
                    charactersIgnoringModifiers: String(character), isARepeat: false, keyCode: code
                ) else { continue }
                panel.sendEvent(event)
            }
        }
        func check(_ isRight: Bool, _ line: String) {
            if !isRight { failures += 1 }
            log("\(isRight ? "" : "FAIL ")QUICKADD \(line)")
        }

        press("n", [.command, .control])
        try? await Task.sleep(for: .milliseconds(700))
        check(panel()?.isKeyWindow == true, "⌃⌘N opened the panel, and it has the keyboard")
        for (mode, appearance) in modes {
            NSApp.appearance = NSAppearance(named: appearance)
            try? await Task.sleep(for: .milliseconds(500))
            if let panel = panel() { capture(panel, to: output.appending(path: "quick-add-empty-\(mode).png")) }
        }
        send("Typed quickly #\(project.key) !high tomorrow *nothing")
        for (mode, appearance) in modes {
            NSApp.appearance = NSAppearance(named: appearance)
            try? await Task.sleep(for: .milliseconds(500))
            if let panel = panel() { capture(panel, to: output.appending(path: "quick-add-\(mode).png")) }
        }
        let chips = model.quickAdd?.chips ?? []
        check(chips.map(\.kind) == ["project", "priority", "due"], "read \(chips.map(\.label)), \(model.quickAdd?.unrecognized ?? "nothing unknown")")
        if let day = chips.last { model.quickAdd?.keep(day) }
        send("\r", code: 36)
        try? await Task.sleep(for: .milliseconds(500))
        let added = model.tasks.first { $0.title == "Typed quickly tomorrow *nothing" }
        check(added?.priority == .high && added?.dueDate == nil && panel() == nil, "Return added what was shown and closed")
        if let added { deleteAdded(added, in: model) }

        model.beginQuickAdd()
        try? await Task.sleep(for: .milliseconds(500))
        send("\u{1B}", code: 53)
        try? await Task.sleep(for: .milliseconds(300))
        check(model.quickAdd == nil && panel() == nil, "Esc closed it")
    }

    private static func deleteAdded(_ task: TaskItem, in model: AppModel) {
        model.attempt { try model.store.deleteTask(id: task.id) }
        model.reloadTasks()
    }
}
#endif
