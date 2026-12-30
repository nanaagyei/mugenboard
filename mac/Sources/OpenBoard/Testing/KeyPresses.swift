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

    /// DIAG, temporary: when the main thread stands still, what it is doing, from `sample`.
    static func watchMainThread() {
        let alive = Beat()
        let started = Date()
        Thread.detachNewThread {
            var told: Set<Int> = []
            while true {
                DispatchQueue.main.async { alive.touch() }
                Thread.sleep(forTimeInterval: 1)
                let still = alive.age
                if still < 5 {
                    if !told.isEmpty { say("DIAG the main thread goes on") }
                    told = []
                    continue
                }
                for mark in [5, 60, 300] where Int(still) >= mark && !told.contains(mark) {
                    told.insert(mark)
                    say("DIAG main thread still for \(Int(still)) s, \(Int(Date().timeIntervalSince(started))) s after the start")
                    let path = "/tmp/Mugen-shots/still-\(Int(Date().timeIntervalSince(started))).txt"
                    let sampler = Process()
                    sampler.executableURL = URL(fileURLWithPath: "/usr/bin/sample")
                    sampler.arguments = ["\(ProcessInfo.processInfo.processIdentifier)", "3", "-file", path]
                    sampler.standardOutput = FileHandle.nullDevice
                    sampler.standardError = FileHandle.nullDevice
                    try? sampler.run()
                    sampler.waitUntilExit()
                    let text = (try? String(contentsOfFile: path, encoding: .utf8)) ?? "no sample"
                    for line in text.split(separator: "\n").drop(while: { !$0.contains("Call graph") }).prefix(110) {
                        say("DIAG | " + line.prefix(260))
                    }
                }
            }
        }
    }

    nonisolated private static func say(_ line: String) {
        FileHandle.standardError.write(Data((line + "\n").utf8))
    }
}

/// DIAG, temporary: when the main thread last answered.
nonisolated private final class Beat: @unchecked Sendable {
    private let lock = NSLock()
    private var last = Date()
    var age: TimeInterval { lock.withLock { Date().timeIntervalSince(last) } }
    func touch() { lock.withLock { last = Date() } }
}
#endif
