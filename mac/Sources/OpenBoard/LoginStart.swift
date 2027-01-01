import AppKit
import ServiceManagement
import SwiftUI

/// Mugen's entry in the list of apps macOS opens at login.
protocol LoginEntry {
    var status: SMAppService.Status { get }
    func register() throws
    func unregister() throws
}

extension SMAppService: LoginEntry {}

/// Stands in for macOS's list in test runs, which must not change what opens at login.
final class MemoryLoginEntry: LoginEntry {
    var status: SMAppService.Status

    init(_ status: SMAppService.Status = .notRegistered) { self.status = status }

    func register() throws { status = .enabled }
    func unregister() throws { status = .notRegistered }
}

/// Opens Mugen at login. macOS's list is the setting itself, so Settings can't say something else than
/// what will happen.
enum LoginStart {
    enum State {
        case off, on
        /// On the list, but the person turned it off in System Settings.
        case turnedOff
    }

    static let entry: any LoginEntry = Launch.isTest ? MemoryLoginEntry() : SMAppService.mainApp

    static func state(of entry: any LoginEntry) -> State {
        switch entry.status {
        case .enabled: .on
        case .requiresApproval: .turnedOff
        // "Not found" is also what macOS says about an app that was never on the list.
        default: .off
        }
    }

    static func turn(_ isOn: Bool, _ entry: any LoginEntry) throws {
        guard isOn != (state(of: entry) != .off) else { return }
        if isOn { try entry.register() } else { try entry.unregister() }
    }

    /// Whether macOS opened Mugen at login, by the event it was started with.
    static func isLogin(_ event: NSAppleEventDescriptor?) -> Bool {
        guard let event, event.eventID == AEEventID(kAEOpenApplication) else { return false }
        return event.paramDescriptor(forKeyword: AEKeyword(keyAEPropData))?.enumCodeValue == OSType(keyAELaunchedAsLogInItem)
    }
}

/// Start at login, in Settings.
struct LoginStartSettings: View {
    var entry: any LoginEntry = LoginStart.entry
    @ViewState private var state = LoginStart.State.off
    @ViewState private var problem: String?

    var body: some View {
        Toggle(isOn: Binding(get: { state != .off }, set: { turn($0) })) {
            Text(SettingEntry.startsAtLogin.title)
            Text("Its window stays hidden until you open Mugen from the Dock or the menu bar.")
        }
        .settingAnchor(.startsAtLogin)
        .onAppear { state = LoginStart.state(of: entry) }
        // The person may come back from System Settings.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            state = LoginStart.state(of: entry)
        }
        if state == .turnedOff {
            LabeledContent {
                Button("Open Login Items…") { SMAppService.openSystemSettingsLoginItems() }
            } label: {
                Label("Turned off in System Settings. Turn Mugen on in the list there.", systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.orange)
            }
        }
        if let problem {
            Label("macOS didn’t change what opens at login: \(problem)", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.orange)
        }
    }

    private func turn(_ isOn: Bool) {
        problem = nil
        do { try LoginStart.turn(isOn, entry) } catch { problem = error.localizedDescription }
        state = LoginStart.state(of: entry)
    }
}
