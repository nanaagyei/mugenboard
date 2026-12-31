import AppKit
import OpenBoardCore
import SwiftUI

struct OpenBoardApp: App {
    @NSApplicationDelegateAdaptor private var appDelegate: AppDelegate
    @ViewState private var launch = Launch.start()

    var body: some Scene {
        Window("Mugen", id: "main") {
            Group {
                switch launch {
                case .ready(let model):
                    ContentView(model: model)
                        .onOpenURL(perform: model.openLink)
                        .modifier(WindowOpener())
                        .runsTestTools(model)
                case .failed(let message):
                    ContentUnavailableView(
                        "Can’t Open Your Data",
                        systemImage: "exclamationmark.triangle",
                        description: Text(message)
                    )
                    .frame(minWidth: 480, minHeight: 320)
                }
            }
            .modifier(Themed())
            .defaultAppStorage(Launch.defaults)
        }
        .defaultSize(width: 1280, height: 800)
        .windowStyle(.hiddenTitleBar)
        .restorationBehavior(.disabled)
        .commands {
            AppCommands(model: launch.model)
        }

        Settings {
            SettingsView(model: launch.model)
                .modifier(Themed())
                .defaultAppStorage(Launch.defaults)
        }
        .defaultSize(width: 880, height: 700)
        .windowResizability(.contentMinSize)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        DockIcon.follow(Launch.defaults)
        Launch.running?.menuBarItem?.refresh()
        // Opened by macOS at login, Mugen stays out of the way.
        if LoginStart.isLogin(NSAppleEventManager.shared().currentAppleEvent) { MainWindow.stepAside(Launch.running) }
    }

    /// While Mugen goes on in the menu bar, ⌘Tab can bring it forward with no window for its commands to show in.
    func applicationDidBecomeActive(_ notification: Notification) {
        guard Launch.running?.menuBarItem?.isShown == true, !MainWindow.hasOne else { return }
        MainWindow.open?()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        Launch.running?.staysInMenuBar() != true
    }
}

enum Launch {
    case ready(AppModel)
    case failed(String)

    var model: AppModel? {
        guard case .ready(let model) = self else { return nil }
        return model
    }

    /// For the app delegate, which SwiftUI makes itself.
    private(set) static var running: AppModel?

    private static let testStore: String? = {
        #if TEST_TOOLS
        if ProcessInfo.processInfo.environment["APP_DRAG_RETURN_TEST"] == "1" {
            // Ignore caller-provided stores for this fixture, even reused paths or symlinks in /tmp.
            let directory = "/tmp/openboard-return-\(UUID().uuidString)"
            do { try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: false) }
            catch { fatalError("Cannot create isolated drag fixture: \(error)") }
            return directory + "/store.sqlite"
        }
        #endif
        return ProcessInfo.processInfo.environment["APP_STORE"]
    }()

    /// Test runs (a store in /tmp) get their own, freshly cleared settings, so they never touch the user's.
    static let defaults: UserDefaults = {
        let defaults: UserDefaults
        if let testStore, isTemporary(testStore) {
            let suite = "io.github.nanaagyei.mugen.test"
            defaults = UserDefaults(suiteName: suite) ?? .standard
            defaults.removePersistentDomain(forName: suite)
            // `APP_SET=cardStyle=solid,workLayout=list` starts a test run with other settings.
            for pair in (ProcessInfo.processInfo.environment["APP_SET"] ?? "").split(separator: ",") {
                let parts = pair.split(separator: "=", maxSplits: 1).map(String.init)
                if parts.count == 2 { defaults.set(parts[1], forKey: parts[0]) }
            }
        } else {
            defaults = .standard
        }
        SettingKey.registerDefaults(in: defaults)
        return defaults
    }()

    static func start() -> Launch {
        let environment = ProcessInfo.processInfo.environment
        let path = testStore ?? defaultStorePath()
        // Test runs keep connector secrets in a file beside their store, never in the Keychain.
        if testStore != nil { setenv("OPENBOARD_SECRETS", "file", 1) }
        do {
            let store = try ProjectStore.open(path: path)
            if environment["APP_SEED"] == "1" {
                guard let testStore, isTemporary(testStore) else {
                    return .failed("Sample data is only written to a store in /tmp (set APP_STORE).")
                }
                try TestTools.seed(store)
            }
            let model = AppModel(store: store, storePath: path, defaults: defaults)
            if testStore == nil {
                Backups.runIfDue(model: model)
                model.sharing.hub.startSyncing()
                model.notices = Notices(model: model)
            }
            model.quickAddHost = QuickAddHost(model: model)
            model.menuBarItem = MenuBarItem(model: model)
            running = model
            return .ready(model)
        } catch {
            return .failed(error.userMessage)
        }
    }

    /// Started on a store in /tmp: tests, seed data, and snapshots.
    static var isTest: Bool { testStore.map(isTemporary) ?? false }

    static func isTemporary(_ path: String) -> Bool {
        path.hasPrefix("/tmp/") || path.hasPrefix("/private/tmp/")
    }

    private static func defaultStorePath() -> String {
        URL.applicationSupportDirectory
            .appending(path: "Mugen", directoryHint: .isDirectory)
            .appending(path: "Mugen.sqlite")
            .path(percentEncoded: false)
    }
}
