#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// Updates in snapshot runs, with a made-up version: `updates-*.png` show the question, the new version in
/// the sidebar, and what's new. An `UPDATES` line checks that one of the two shows, never both.
extension SnapshotRunner {
    static func captureUpdates(model: AppModel, window: NSWindow, output: URL) async {
        model.isPretendingUpdate = true
        let new = NewVersion(
            version: "0.4.0",
            notes: "## What’s new\n\n- **Saved views** keep a filter under a name\n- Reminders for due dates\n\n### Fixed\n\n- The time shows AM and PM",
            page: "https://github.com/nanaagyei/mugenboard/releases/tag/v0.4.0", isHidden: false)
        var isRight = true
        for (name, permission, version) in [("question", .notAsked, nil), ("new", .yes, new)] as [(String, UpdatePermission, NewVersion?)] {
            model.update = UpdateState(current: "0.3.0", permission: permission, newVersion: version, checkedAt: 1)
            isRight = isRight && model.asksAboutUpdates == (version == nil) && model.newVersion == version
            for (mode, appearance) in modes {
                NSApp.appearance = NSAppearance(named: appearance)
                try? await Task.sleep(for: .milliseconds(600))
                capture(window, to: output.appending(path: "updates-\(name)-\(mode).png"))
            }
        }
        await captureSheets(window: window, output: output) {
            model.versionBeingRead = new
        } dismiss: {
            model.versionBeingRead = nil
        } name: { "updates-whats-new-\($0)" }
        if !isRight { failures += 1 }
        log("\(isRight ? "" : "FAIL ")UPDATES the question, then the new version, in the sidebar")
        model.isPretendingUpdate = false
        model.reloadUpdate()
    }
}
#endif
