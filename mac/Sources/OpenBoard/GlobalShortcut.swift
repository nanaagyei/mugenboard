import Carbon.HIToolbox
import Foundation
import Observation

/// A key and its modifiers, in Carbon's numbers.
struct ShortcutKeys: Equatable {
    let code: Int
    let modifiers: Int
}

/// The shortcut that opens Quick Add from any app. Off until the person picks one: it takes the keys away
/// from other programs. All with Space, which is in one place on every keyboard layout.
enum QuickAddShortcut: String, CaseIterable, Identifiable {
    case off, shiftCommandSpace, optionSpace, shiftOptionSpace

    var id: Self { self }

    var title: String {
        switch self {
        case .off: "Off"
        case .shiftCommandSpace: "⇧⌘Space"
        case .optionSpace: "⌥Space"
        case .shiftOptionSpace: "⌥⇧Space"
        }
    }

    var keys: ShortcutKeys? {
        switch self {
        case .off: nil
        case .shiftCommandSpace: ShortcutKeys(code: kVK_Space, modifiers: shiftKey | cmdKey)
        case .optionSpace: ShortcutKeys(code: kVK_Space, modifiers: optionKey)
        case .shiftOptionSpace: ShortcutKeys(code: kVK_Space, modifiers: shiftKey | optionKey)
        }
    }
}

/// A shortcut macOS tells Mugen about whichever app is in front, while Mugen is open. It needs no permission
/// from the person: Mugen hears of this one combination and no other key.
@Observable
final class GlobalShortcut {
    /// macOS uses the chosen combination, or another program asked for it alone. One that shares its
    /// combination can't be found out.
    private(set) var isTaken = false
    @ObservationIgnored private var registration: EventHotKeyRef?
    fileprivate static var pressed: (() -> Void)?
    private static var isListening = false

    /// What the shortcut does. There is one in the app.
    static func onPress(_ action: @escaping () -> Void) { pressed = action }

    func use(_ shortcut: QuickAddShortcut) {
        if let registration { UnregisterEventHotKey(registration) }
        registration = nil
        guard let keys = shortcut.keys else {
            isTaken = false
            return
        }
        guard !Self.isUsed(keys, by: Self.systemShortcuts()) else {
            isTaken = true
            return
        }
        Self.listen()
        // "MUGN". Only a program that asks for the keys alone is told when another one has them.
        let status = RegisterEventHotKey(
            UInt32(keys.code), UInt32(keys.modifiers), EventHotKeyID(signature: 0x4D55_474E, id: 1),
            GetApplicationEventTarget(), OptionBits(kEventHotKeyExclusive), &registration
        )
        isTaken = status != noErr
    }

    private static func listen() {
        guard !isListening else { return }
        var event = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        isListening = InstallEventHandler(GetApplicationEventTarget(), shortcutPressed, 1, &event, nil, nil) == noErr
    }

    /// The shortcuts in System Settings › Keyboard.
    private static func systemShortcuts() -> [[String: Any]] {
        var list: Unmanaged<CFArray>?
        guard CopySymbolicHotKeys(&list) == noErr else { return [] }
        return list?.takeRetainedValue() as? [[String: Any]] ?? []
    }

    static func isUsed(_ keys: ShortcutKeys, by shortcuts: [[String: Any]]) -> Bool {
        let modifiers = cmdKey | shiftKey | optionKey | controlKey
        return shortcuts.contains { shortcut in
            shortcut["kHISymbolicHotKeyEnabled"] as? Bool == true
                && shortcut["kHISymbolicHotKeyCode"] as? Int == keys.code
                && (shortcut["kHISymbolicHotKeyModifiers"] as? Int).map { $0 & modifiers } == keys.modifiers
        }
    }
}

/// Carbon calls it on the main thread.
nonisolated private func shortcutPressed(_: EventHandlerCallRef?, _: EventRef?, _: UnsafeMutableRawPointer?) -> OSStatus {
    MainActor.assumeIsolated { GlobalShortcut.pressed?() }
    return noErr
}
