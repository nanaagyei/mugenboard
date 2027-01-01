#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// The menu bar item in snapshot runs. The `MENUBAR` lines say whether Mugen goes on when its window closes
/// and comes back from the menu. Last of all, since the window can be another one afterwards.
extension SnapshotRunner {
    static func checkMenuBar(model: AppModel, output: URL) async {
        func check(_ isRight: Bool, _ line: String) {
            if !isRight { failures += 1 }
            log("\(isRight ? "" : "FAIL ")MENUBAR \(line)")
        }
        guard let project = model.projects.first, let bar = model.menuBarItem else { return }
        check(!bar.isShown, "off at first")
        var task = model.attempt { try model.store.createTask(laneId: model.lanes(forProject: project.id)[1].id, title: "From the menu bar", atTop: true) }
        task?.dueDate = Day.today
        if let due = task { model.attempt { try model.store.updateTask(task: due) } }
        model.reload()

        model.defaults.set(true, forKey: SettingKey.menuBarItem)
        bar.refresh()
        try? await Task.sleep(for: .milliseconds(500))
        check(bar.item?.button?.image?.isTemplate == true, "the item shows Mugen's mark")
        if let window = bar.item?.button?.window { capture(window, to: output.appending(path: "menu-bar-item.png")) }
        guard let menu = bar.item?.menu else { return }
        func choose(_ title: String) {
            bar.menuNeedsUpdate(menu)
            let index = menu.items.firstIndex { $0.title.hasSuffix(title) }
            check(index != nil, "the menu has “\(title)”")
            if let index { menu.performActionForItem(at: index) }
        }
        func closeAll() async {
            for window in NSApp.windows where window.isVisible && window.canBecomeMain { window.close() }
            try? await Task.sleep(for: .milliseconds(1000))
        }

        await closeAll()
        check(!MainWindow.hasOne && NSApp.isHidden && !model.inbox.isInFront, "closing the window left Mugen open, out of sight")
        choose("Open Mugen")
        try? await Task.sleep(for: .milliseconds(1500))
        check(MainWindow.hasOne && !NSApp.isHidden, "Open Mugen brought the window back")

        await closeAll()
        choose("Quick Add…")
        try? await Task.sleep(for: .milliseconds(700))
        check(NSApp.windows.contains { $0 is QuickAddPanel && $0.isVisible } && !MainWindow.hasOne, "Quick Add opened without the window")
        model.quickAdd = nil

        choose("From the menu bar")
        try? await Task.sleep(for: .milliseconds(1500))
        check(MainWindow.hasOne && task != nil && model.selectedTaskID == task?.id, "an item in the menu opened")

        // As macOS opens it at login.
        MainWindow.stepAside(model)
        try? await Task.sleep(for: .milliseconds(1000))
        check(NSApp.isHidden && !MainWindow.hasOne, "hidden as after login")
        choose("Open Mugen")
        try? await Task.sleep(for: .milliseconds(1500))
        check(MainWindow.hasOne, "and opened from there")

        model.defaults.set(false, forKey: SettingKey.menuBarItem)
        bar.refresh()
        check(!bar.isShown, "turned off again")
    }
}
#endif
