#if TEST_TOOLS
import AppKit
import Carbon.HIToolbox

/// The key presses of snapshot runs.
extension SnapshotRunner {
    /// Where the keys pressed here are on a US keyboard.
    private static let keyCodes: [String: Int] = [
        "d": kVK_ANSI_D, "g": kVK_ANSI_G, "h": kVK_ANSI_H, "i": kVK_ANSI_I, "j": kVK_ANSI_J, "k": kVK_ANSI_K,
        "m": kVK_ANSI_M, "n": kVK_ANSI_N, "o": kVK_ANSI_O, "p": kVK_ANSI_P, "r": kVK_ANSI_R, "s": kVK_ANSI_S,
        "u": kVK_ANSI_U, "v": kVK_ANSI_V, "y": kVK_ANSI_Y, "1": kVK_ANSI_1, "3": kVK_ANSI_3, "5": kVK_ANSI_5,
        "]": kVK_ANSI_RightBracket,
    ]

    /// The event the keyboard makes: the system fills in the characters from the key and its modifiers.
    static func keyboardEvent(_ key: String, _ modifiers: NSEvent.ModifierFlags) -> NSEvent? {
        guard let code = keyCodes[key], let press = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(code), keyDown: true)
        else { return nil }
        var flags: CGEventFlags = []
        if modifiers.contains(.command) { flags.insert(.maskCommand) }
        if modifiers.contains(.shift) { flags.insert(.maskShift) }
        if modifiers.contains(.option) { flags.insert(.maskAlternate) }
        if modifiers.contains(.control) { flags.insert(.maskControl) }
        press.flags = flags
        return NSEvent(cgEvent: press)
    }

    static func madeUpEvent(_ key: String, _ modifiers: NSEvent.ModifierFlags, keyCode: UInt16) -> NSEvent? {
        // The app may not be frontmost while another app has focus; the visible main window still takes the key.
        let window = NSApp.keyWindow ?? NSApp.mainWindow ?? NSApp.windows.first { $0.isVisible && $0.canBecomeMain }
        return NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window?.windowNumber ?? 0, context: nil, characters: key, charactersIgnoringModifiers: key,
            isARepeat: false, keyCode: keyCode
        )
    }

    /// DIAG, temporary: which item of the real menus each kind of event matches. Nothing runs: it asks a copy.
    static func probeKeys() {
        final class Pressed: NSObject {
            var titles: [String] = []
            @objc func press(_ item: NSMenuItem) { titles.append(item.title) }
        }
        let pressed = Pressed()
        let bar = NSMenu()
        for top in NSApp.mainMenu?.items ?? [] {
            top.submenu.map { $0.delegate?.menuNeedsUpdate?($0); $0.update() }
            let (holder, menu) = (NSMenuItem(), NSMenu())
            menu.autoenablesItems = false
            for real in top.submenu?.items ?? [] where !real.keyEquivalent.isEmpty {
                if "kjsn".contains(real.keyEquivalent.lowercased()) {
                    log("DIAG item \(top.title) › \(real.title): '\(real.keyEquivalent)' mask \(real.keyEquivalentModifierMask.rawValue) enabled \(real.isEnabled)")
                }
                let item = NSMenuItem(title: real.title, action: #selector(Pressed.press), keyEquivalent: real.keyEquivalent)
                item.keyEquivalentModifierMask = real.keyEquivalentModifierMask
                item.target = pressed
                item.isEnabled = real.isEnabled
                menu.addItem(item)
            }
            holder.submenu = menu
            bar.addItem(holder)
        }
        for key in ["k", "j", "s", "n"] {
            for modifiers: NSEvent.ModifierFlags in [[.command], [.command, .shift]] {
                let isShifted = modifiers.contains(.shift)
                let typed = isShifted ? key.uppercased() : key
                let code = UInt16(keyCodes[key] ?? 0)
                func made(_ characters: String, _ code: UInt16) -> NSEvent? {
                    NSEvent.keyEvent(
                        with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: 0, context: nil, characters: characters, charactersIgnoringModifiers: typed,
                        isARepeat: false, keyCode: code)
                }
                let events = [
                    ("before, code 0", made(typed, 0)), ("before, real code", made(typed, code)),
                    ("small letter, real code", made(key, code)), ("keyboard", keyboardEvent(key, modifiers)),
                ]
                for (name, event) in events {
                    guard let event else { log("DIAG \(name): no event"); continue }
                    pressed.titles = []
                    let handled = bar.performKeyEquivalent(with: event)
                    log("DIAG \(isShifted ? "⇧" : "")⌘\(key) \(name) ('\(event.characters ?? "-")' '\(event.charactersIgnoringModifiers ?? "-")' \(event.keyCode)) -> \(handled) \(pressed.titles)")
                }
            }
        }
    }
}
#endif
