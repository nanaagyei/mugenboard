import Foundation

/// Quick Add: one line that becomes a work item, in a small panel (`QuickAddPanel`).
extension AppModel {
    /// From the menu it closes what else is open, as everything does. From another app it leaves that alone:
    /// nobody there sees the sheet whose text would be lost.
    func beginQuickAdd(fromAnyApp: Bool = false) {
        if quickAdd == nil {
            quickAdd = QuickAdd(store: store, isFromAnyApp: fromAnyApp)
        } else {
            quickAddHost?.comeForward()
        }
    }

    func addQuickItem() {
        guard let quickAdd, quickAdd.add(onTop: newTasksGoOnTop) else { return }
        self.quickAdd = nil
        reloadTasks()
    }

    /// Asks macOS for the shortcut chosen in Settings, again too: a program that had it may be gone.
    func useQuickAddShortcut() {
        quickAddShortcut.use(defaults.choice(SettingKey.quickAddShortcut, default: QuickAddShortcut.off))
    }
}
