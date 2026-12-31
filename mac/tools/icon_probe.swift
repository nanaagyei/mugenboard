// TEMPORARY: asks macOS for the icons of the files given and draws them, without any of Mugen's code.
// Leaves with 1 when the system hasn't answered after a minute.
import AppKit

setvbuf(stdout, nil, _IONBF, 0)
let start = Date()
func say(_ text: String) { print(String(format: "ICONS %.2f s: ", Date().timeIntervalSince(start)) + text) }

Thread.detachNewThread {
    Thread.sleep(forTimeInterval: 60)
    say("no answer")
    exit(1)
}
for path in CommandLine.arguments.dropFirst() {
    let icon = NSWorkspace.shared.icon(forFile: path)
    say("asked for \(path)")
    let image = icon.cgImage(forProposedRect: nil, context: nil, hints: nil)
    say("drawn, \(image?.width ?? 0) wide")
}
