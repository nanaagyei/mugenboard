#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// Saved views in snapshot runs: `views-*.png` show the sheet, a project's view, and one of all projects,
/// and a `VIEWS` line checks ⇧⌘V. It takes its views away after.
extension SnapshotRunner {
    static func captureViews(model: AppModel, window: NSWindow, output: URL) async {
        guard let project = model.projects.first else { return }
        let layout = model.defaults.string(forKey: SettingKey.workLayout)
        model.destination = .project(project.id)
        model.projectTab = .workItems
        model.priorityFilter = [.urgent, .high]
        try? await Task.sleep(for: .milliseconds(400))
        press("v", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(900))
        let opened = model.viewBeingSaved != nil && window.attachedSheet != nil
        model.viewBeingSaved = nil
        try? await Task.sleep(for: .milliseconds(500))
        await captureSheets(window: window, output: output) {
            model.beginSavingView()
            model.viewBeingSaved?.view.name = "Most important"
        } dismiss: {
            model.viewBeingSaved = nil
        } name: { "views-save-\($0)" }

        let filter = model.filter
        let made = [(String?.some(project.id), "Most important"), (nil, "Important everywhere")].compactMap { place, name in
            try? model.store.saveView(view: SavedView(id: "", projectId: place, name: name, filter: filter, isList: false, isPartial: false))
        }
        model.reload()
        var isRight = made.count == 2
        for (view, name) in zip(made, ["project", "all"]) {
            model.show(view)
            isRight = isRight && model.openView?.id == view.id
            for (mode, appearance) in modes {
                NSApp.appearance = NSAppearance(named: appearance)
                try? await Task.sleep(for: .milliseconds(700))
                capture(window, to: output.appending(path: "views-\(name)-\(mode).png"))
            }
        }
        if !(opened && isRight) { failures += 1 }
        log("\(opened && isRight ? "" : "FAIL ")VIEWS ⇧⌘V opened Save View \(opened), both views open and lit \(isRight)")
        for view in made { model.delete(view) }
        model.defaults.set(layout, forKey: SettingKey.workLayout)
        model.destination = .project(project.id)
        model.clearFilters()
    }
}
#endif
