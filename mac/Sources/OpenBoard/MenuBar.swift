import AppKit
import OpenBoardCore
import SwiftUI

/// What the menu bar item's menu says about today: what is late, what is due, and how many more there are.
struct MenuBarToday {
    static let longest = 10
    static let longestTitle = 60

    let late: [TaskItem]
    let today: [TaskItem]
    let more: Int

    /// Every project's. In a shared one, what is assigned to someone else is theirs to think of.
    init(_ model: AppModel) {
        let tasks = model.projects.flatMap { model.tasks(forProject: $0.id) }
            .filter { model.assignee(of: $0)?.isMe != false }
        let due = HomeAgenda(tasks: tasks, projectIDs: model.projects.map(\.id))
        late = Array(due.late.prefix(Self.longest))
        today = Array(due.today.prefix(Self.longest - late.count))
        more = due.late.count + due.today.count - late.count - today.count
    }

    static func text(_ identifier: String, _ title: String) -> String {
        var words = title.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        if words.isEmpty { words = "Untitled" }
        if words.count > longestTitle {
            words = words.prefix(longestTitle - 1).trimmingCharacters(in: .whitespaces) + "…"
        }
        return "\(identifier)  \(words)"
    }
}

/// Mugen's item in the menu bar, while the person wants one (Settings › General). Mugen then stays open
/// when its window closes. It keeps its place in the Dock, so it can always be reached.
final class MenuBarItem: NSObject, NSMenuDelegate {
    private weak var model: AppModel?
    private(set) var item: NSStatusItem?

    var isShown: Bool { item != nil }

    init(model: AppModel) {
        self.model = model
        super.init()
    }

    /// Shows or removes the item, as the setting says.
    func refresh() {
        guard let model, model.defaults.bool(forKey: SettingKey.menuBarItem) else {
            if let item { NSStatusBar.system.removeStatusItem(item) }
            item = nil
            return
        }
        guard item == nil else { return }
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = Self.mark()
        item.button?.toolTip = "Mugen"
        item.button?.setAccessibilityLabel("Mugen")
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        self.item = item
    }

    /// Mugen's own mark. macOS takes only its shape, and colors it to suit the menu bar.
    private static func mark() -> NSImage? {
        let renderer = ImageRenderer(content: AppIconGlyph(style: .mugen, color: .black).frame(width: 18, height: 18))
        renderer.scale = 2
        let image = renderer.nsImage
        image?.isTemplate = true
        return image
    }

    /// Filled each time it opens.
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let model else { return }
        let due = MenuBarToday(model)
        for (title, tasks) in [("Late", due.late), ("Today", due.today)] where !tasks.isEmpty {
            menu.addItem(.sectionHeader(title: title))
            for task in tasks {
                add(MenuBarToday.text(model.identifier(of: task), task.title), #selector(openTask), to: menu).representedObject = task.id
            }
        }
        if due.late.isEmpty && due.today.isEmpty {
            menu.addItem(NSMenuItem(title: "Nothing due today", action: nil, keyEquivalent: ""))
        }
        // Like a reminder of several: Home has them all.
        if due.more > 0 { add("\(due.more) more…", #selector(openTask), to: menu) }
        menu.addItem(.separator())
        add("Quick Add…", #selector(quickAdd), to: menu)
        add("Open Mugen", #selector(openMugen), to: menu)
        menu.addItem(.separator())
        add("Quit Mugen", #selector(quit), to: menu)
    }

    @discardableResult
    private func add(_ title: String, _ action: Selector, to menu: NSMenu) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        item.target = self
        menu.addItem(item)
        return item
    }

    @objc private func openTask(_ sender: NSMenuItem) {
        model?.openReminder(sender.representedObject as? String ?? "")
        MainWindow.comeForward()
    }

    @objc private func quickAdd() { model?.beginQuickAdd(fromAnyApp: true) }
    @objc private func openMugen() { MainWindow.comeForward() }
    @objc private func quit() { NSApp.terminate(nil) }
}

/// The main window while Mugen goes on without it.
enum MainWindow {
    /// SwiftUI's way to open it again. Kept from its first showing, since only a view can get at it.
    static var open: (() -> Void)?

    static func comeForward() {
        if NSApp.isHidden { NSApp.unhide(nil) }
        open?()
        NSApp.activate()
    }

    /// Out of sight, with the app from before in front again.
    static func stepAside(_ model: AppModel?) {
        NSApp.hide(nil)
        // An app that never was in front isn't told that it no longer is.
        model?.isInFrontChanged(false)
    }

    /// Whether there is a window to work in, on the screen or in the Dock.
    static var hasOne: Bool {
        NSApp.windows.contains { $0.canBecomeMain && ($0.isVisible || $0.isMiniaturized) }
    }
}

extension AppModel {
    /// The last window closed. Returns whether Mugen goes on in the menu bar.
    func staysInMenuBar() -> Bool {
        guard menuBarItem?.isShown == true else { return false }
        // Once AppKit is done closing.
        Task {
            guard !MainWindow.hasOne else { return }
            MainWindow.stepAside(self)
            guard let notices, !defaults.bool(forKey: SettingKey.menuBarNoticeShown) else { return }
            defaults.set(true, forKey: SettingKey.menuBarNoticeShown)
            notices.showStillOpen()
        }
        return true
    }
}

/// Remembers how to open the window it's in.
struct WindowOpener: ViewModifier {
    @Environment(\.openWindow) private var openWindow

    func body(content: Content) -> some View {
        content.onAppear { MainWindow.open = { openWindow(id: "main") } }
    }
}

/// The menu bar item, in Settings.
struct MenuBarSettings: View {
    let model: AppModel
    @AppStorage(SettingKey.menuBarItem) private var isOn = false

    var body: some View {
        Toggle(isOn: $isOn) {
            Text(SettingEntry.menuBarItem.title)
            Text("Shows what is late and due today, and Quick Add. Mugen then stays open when you close its window. ⌘Q still quits.")
        }
        .settingAnchor(.menuBarItem)
        .onChange(of: isOn) { model.menuBarItem?.refresh() }
    }
}
