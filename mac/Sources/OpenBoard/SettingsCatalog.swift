import SwiftUI

extension SettingsTab {
    var title: String {
        switch self {
        case .general: "General"
        case .appearance: "Appearance"
        case .sidebar: "Sidebar"
        case .board: "Board"
        case .data: "Data"
        case .gitHub: "GitHub"
        case .agents: "Agents"
        case .connectors: "Connectors"
        case .icon: "Icon"
        }
    }

    var symbol: String {
        switch self {
        case .general: "gearshape"
        case .appearance: "paintpalette"
        case .sidebar: "sidebar.left"
        case .board: "rectangle.split.3x1"
        case .data: "externaldrive"
        case .gitHub: "arrow.triangle.pull"
        case .agents: "terminal"
        case .connectors: "puzzlepiece.extension"
        case .icon: "app.dashed"
        }
    }
}

/// A control in the Settings window as search sees it. ⌘K lists the matches under Settings and opens
/// the pane with the control highlighted (`AppModel.revealedSetting`, `settingAnchor`). The window
/// takes its labels from here, so a result reads the same as the control it points to.
struct SettingEntry: Identifiable {
    let id: String
    let pane: SettingsTab
    let title: String
    var section: String?
    /// Words people search for that the title lacks: synonyms and the control's option names.
    var keywords = ""

    var isPane: Bool { id == Self.paneID(pane) }

    static func paneID(_ pane: SettingsTab) -> String { "pane-\(pane.rawValue)" }

    /// Where the control lives, as the result shows it: "Appearance › Page frame".
    var location: String {
        [pane.title, section].compactMap(\.self).joined(separator: " › ")
    }

    /// The settings matching `query`: every word must start a word of the title, section, or keywords.
    /// Matches in the title come first. There are about 30 entries, so a scan per keystroke is enough.
    static func matching(_ query: String) -> [SettingEntry] {
        let words = Self.words(in: query)
        guard !words.isEmpty else { return [] }
        let found = all.filter { matches(words, in: $0.title + " " + ($0.section ?? "") + " " + $0.keywords) }
        let inTitle = found.filter { matches(words, in: $0.title) }
        return inTitle + found.filter { entry in !inTitle.contains { $0.id == entry.id } }
    }

    private static func matches(_ words: [String], in text: String) -> Bool {
        let haystack = Self.words(in: text)
        return words.allSatisfy { word in haystack.contains { $0.hasPrefix(word) } }
    }

    private static func words(in text: String) -> [String] {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            .split(whereSeparator: { !$0.isLetter && !$0.isNumber })
            .map(String.init)
    }
}

extension SettingEntry {
    static let pageFrameSection = "Page frame"
    static let showOnCardsSection = "Show on cards"
    static let appIconSection = "App icon"

    private static func options<Option: CaseIterable>(_ type: Option.Type, _ title: (Option) -> String) -> String {
        type.allCases.map(title).joined(separator: " ")
    }

    // General
    static let you = SettingEntry(
        id: "you", pane: .general, title: "Your name",
        keywords: "person people profile me picture avatar emoji color assignee")
    static let launchPage = SettingEntry(
        id: SettingKey.launchPage, pane: .general, title: "Open at launch",
        keywords: "start startup open " + options(LaunchPage.self, \.title))
    static let newTaskPosition = SettingEntry(
        id: SettingKey.newTaskPosition, pane: .general, title: "Add new tasks to the",
        keywords: "new work item task position order " + options(NewTaskPosition.self, \.title))
    static let quickAddShortcut = SettingEntry(
        id: SettingKey.quickAddShortcut, pane: .general, title: "Quick Add from any app",
        keywords: "shortcut hotkey global keyboard new task line capture")
    static let menuBarItem = SettingEntry(
        id: SettingKey.menuBarItem, pane: .general, title: "Keep Mugen in the menu bar",
        keywords: "status item icon tray background close window quit running today")
    static let startsAtLogin = SettingEntry(
        id: "startsAtLogin", pane: .general, title: "Open Mugen at login",
        keywords: "start startup log sign in items launch automatically boot")
    static let commitDestination = SettingEntry(
        id: SettingKey.commitDestination, pane: .general, title: "Open commits in",
        keywords: "git repository github gitnav viewer")
    static let confirmDeletes = SettingEntry(
        id: SettingKey.confirmDeletes, pane: .general, title: "Ask before deleting tasks",
        keywords: "confirm delete warning alert")
    static let morningReminder = SettingEntry(
        id: "morningReminder", pane: .general, title: "Remind me each morning of what is due",
        keywords: "notification due date late overdue today time alarm")
    static let webImages = SettingEntry(
        id: "webImages", pane: .general, title: "Show images from the web in notes",
        keywords: "picture photo load remote internet github privacy address")
    static let notifiesInbox = SettingEntry(
        id: SettingKey.notifiesInbox, pane: .general, title: "Notify me about my Inbox",
        keywords: "notification mention comment answer assigned shared people alert")

    static let updates = SettingEntry(
        id: "updates", pane: .general, title: "Look for a new version once a day",
        keywords: "update upgrade release download latest check github")
    static let command = SettingEntry(
        id: "command", pane: .general, title: "The mugen command",
        keywords: "terminal shell path install cli mcp agents openboard")

    // Appearance
    static let appearance = SettingEntry(
        id: SettingKey.appearance, pane: .appearance, title: "Theme",
        keywords: "appearance mode dark light night system")
    static let accent = SettingEntry(
        id: SettingKey.accent, pane: .appearance, title: "Accent color",
        keywords: "colour tint highlight " + options(AccentChoice.self, \.title))
    static let interfaceStyle = SettingEntry(
        id: SettingKey.interfaceStyle, pane: .appearance, title: "Interface style",
        keywords: "buttons panels glass solid transparent " + options(SurfaceStyle.self, \.title))
    static let homeStyle = SettingEntry(
        id: SettingKey.homeStyle, pane: .appearance, title: "Home page",
        keywords: "start overview dashboard today layout " + options(HomeStyle.self, \.title))
    static let overviewStyle = SettingEntry(
        id: SettingKey.overviewStyle, pane: .appearance, title: "Project overview",
        keywords: "progress timeline modules layout " + options(OverviewStyle.self, \.title))
    static let homeShape = SettingEntry(
        id: SettingKey.homeShape, pane: .appearance, title: "Shapes on Home and Overview",
        keywords: "corners round curved full bleed " + options(HomeShape.self, \.title))
    static let density = SettingEntry(
        id: SettingKey.density, pane: .appearance, title: "Card density",
        keywords: "spacing size " + options(CardDensity.self, \.title))
    static let pageFrame = SettingEntry(
        id: SettingKey.pageFrame, pane: .appearance, title: "Frame around the page", section: pageFrameSection,
        keywords: "border inset window show hide")
    static let pageFrameWidth = SettingEntry(
        id: SettingKey.pageFrameWidth, pane: .appearance, title: "Frame width", section: pageFrameSection,
        keywords: "border margin inset size")
    static let pageCornerRadius = SettingEntry(
        id: SettingKey.pageCornerRadius, pane: .appearance, title: "Page corners", section: pageFrameSection,
        keywords: "corner radius rounded round")
    static let pageFrameInFullScreen = SettingEntry(
        id: SettingKey.pageFrameInFullScreen, pane: .appearance, title: "In full screen", section: pageFrameSection,
        keywords: "fullscreen " + options(FullScreenFrame.self, \.title))

    // Sidebar
    static let sidebarAutoHides = SettingEntry(
        id: SettingKey.sidebarAutoHides, pane: .sidebar, title: "Show the hidden sidebar when pointing at the left edge",
        keywords: "peek hover auto hide reveal mouse")
    static let themeTint = SettingEntry(
        id: SettingKey.themeTint, pane: .sidebar, title: "Project theme",
        keywords: "color colour tint gradient " + options(ThemeTint.self, \.title))
    static let swipeBetweenProjects = SettingEntry(
        id: SettingKey.swipeBetweenProjects, pane: .sidebar, title: "Switch projects with a two-finger swipe or the mouse's back and forward buttons",
        keywords: "trackpad gesture space mouse button back forward")
    static let sidebarShowsPlanning = SettingEntry(
        id: SettingKey.sidebarShowsPlanning, pane: .sidebar, title: "Show modules and labels",
        keywords: "planning hide")

    // Board
    static let cardStyle = SettingEntry(
        id: SettingKey.cardStyle, pane: .board, title: "Cards",
        keywords: "card style glass solid transparent " + options(SurfaceStyle.self, \.title))
    static let showTaskID = SettingEntry(
        id: SettingKey.showTaskID, pane: .board, title: "Type and ID", section: showOnCardsSection,
        keywords: "card identifier kind")
    static let showPriority = SettingEntry(
        id: SettingKey.showPriority, pane: .board, title: "Priority", section: showOnCardsSection, keywords: "card")
    static let showLabels = SettingEntry(
        id: SettingKey.showLabels, pane: .board, title: "Labels", section: showOnCardsSection, keywords: "card tags")
    static let showDueDate = SettingEntry(
        id: SettingKey.showDueDate, pane: .board, title: "Due date", section: showOnCardsSection,
        keywords: "card deadline")
    static let showModule = SettingEntry(
        id: SettingKey.showModule, pane: .board, title: "Module", section: showOnCardsSection, keywords: "card")
    static let showAssignee = SettingEntry(
        id: SettingKey.showAssignee, pane: .board, title: "Assignee", section: showOnCardsSection,
        keywords: "card person people picture")
    static let showBacklogColumn = SettingEntry(
        id: SettingKey.showBacklogColumn, pane: .board, title: "Show the Backlog as the first Kanban column",
        keywords: "lane hide")
    static let showSubtasks = SettingEntry(
        id: SettingKey.showSubtasks, pane: .board, title: "Subtasks as cards", keywords: "parent child hide board")
    static let doneWindow = SettingEntry(
        id: SettingKey.doneWindow, pane: .board, title: "Done lanes show",
        keywords: "finished completed hide old " + options(DoneWindow.self, \.title))
    static let swimlanes = SettingEntry(
        id: SettingKey.swimlanes, pane: .board, title: "Swimlanes",
        keywords: "group row kanban " + options(SwimlaneGroup.self, \.title))

    // Data
    static let dataFile = SettingEntry(
        id: "dataFile", pane: .data, title: "Data file",
        keywords: "location path folder sqlite database storage show in finder")
    static let automaticBackups = SettingEntry(
        id: SettingKey.automaticBackups, pane: .data, title: "Back up automatically every day",
        keywords: "backup daily")
    static let backUpAttachments = SettingEntry(
        id: SettingKey.backUpAttachments, pane: .data, title: "Include attachments in backups",
        keywords: "attached files images copy restore")
    static let lastBackup = SettingEntry(
        id: SettingKey.lastBackupAt, pane: .data, title: "Last backup",
        keywords: "back up now backups show restore")
    static let transfer = SettingEntry(
        id: "transfer", pane: .data, title: "Import and export",
        keywords: "json move copy another mac migrate")

    // GitHub
    static let gitHubAccount = SettingEntry(
        id: "gitHubAccount", pane: .gitHub, title: "Account",
        keywords: "github sign in login connect disconnect code gh")
    static let gitHubProjects = SettingEntry(
        id: "gitHubProjects", pane: .gitHub, title: "Linked projects",
        keywords: "github repository repositories issues sync pull requests")

    // Agents
    static let providers = SettingEntry(
        id: "providers", pane: .agents, title: "Add Provider",
        keywords: "model API key Anthropic Google OpenAI OpenRouter local")
    static let agentTools = SettingEntry(
        id: "agentTools", pane: .agents, title: "Agents on this Mac",
        keywords: "ai claude code codex opencode gemini cli installed version command add")
    static let defaultAgent = SettingEntry(
        id: "defaultAgent", pane: .agents, title: "Default agent",
        keywords: "ai claude code codex opencode gemini cli project")

    static let agentTerminal = SettingEntry(
        id: "agentTerminal", pane: .agents, title: "Terminal app",
        keywords: "iterm ghostty kitty warp open agent window")
    static let agentOffer = SettingEntry(
        id: "agentOffer", pane: .agents, title: "Offer to start an agent when I move an item to In Progress",
        keywords: "ask doing automatic ai")

    // Icon
    static let appIconLook = SettingEntry(
        id: SettingKey.appIconLook, pane: .icon, title: "Look", section: appIconSection,
        keywords: "dock icon " + options(AppIconLook.self, \.title))
    static let appIcon = SettingEntry(
        id: SettingKey.appIcon, pane: .icon, title: "App icon", section: appIconSection,
        keywords: "dock style " + options(AppIconStyle.self, \.title))

    /// Every pane, every control, then the installed connectors' settings, in window order.
    static var all: [SettingEntry] { fixed + connectorEntries }

    /// Each installed connector's settings, so search and ⌘K find "GitHub token". Set when the
    /// connectors load (`AppModel.reloadConnectors`).
    static var connectorEntries: [SettingEntry] = []

    /// The id of a connector's setting row.
    static func connectorID(_ connector: String, _ key: String) -> String { "connector.\(connector).\(key)" }

    private static let fixed: [SettingEntry] = SettingsTab.allCases.map { pane in
        SettingEntry(id: paneID(pane), pane: pane, title: "\(pane.title) Settings", keywords: "preferences")
    } + [
        you, launchPage, newTaskPosition, quickAddShortcut, menuBarItem, startsAtLogin, commitDestination, confirmDeletes, notifiesInbox, morningReminder, webImages, updates, command,
        appearance, accent, interfaceStyle, homeStyle, overviewStyle, homeShape, density, pageFrame, pageFrameWidth, pageCornerRadius, pageFrameInFullScreen,
        sidebarAutoHides, themeTint, swipeBetweenProjects, sidebarShowsPlanning,
        cardStyle, showTaskID, showPriority, showLabels, showDueDate, showModule, showAssignee, showBacklogColumn, showSubtasks, swimlanes, doneWindow,
        dataFile, automaticBackups, backUpAttachments, lastBackup, transfer,
        gitHubAccount, gitHubProjects,
        providers, agentTools, defaultAgent, agentTerminal, agentOffer,
        appIconLook, appIcon,
    ]
}

private struct RevealedSettingKey: EnvironmentKey {
    static let defaultValue: String? = nil
}

extension EnvironmentValues {
    /// The setting the Settings window is pointing out, from `AppModel.revealedSetting`.
    var revealedSetting: String? {
        get { self[RevealedSettingKey.self] }
        set { self[RevealedSettingKey.self] = newValue }
    }
}

extension View {
    /// Marks the row of `entry`, so search can scroll to it and point it out with a short highlight.
    func settingAnchor(_ entry: SettingEntry) -> some View {
        modifier(SettingAnchor(id: entry.id))
            .id(entry.id)
    }

    /// The same for a row made at run time, such as a connector's setting.
    func settingAnchor(id: String) -> some View {
        modifier(SettingAnchor(id: id))
            .id(id)
    }
}

private struct SettingAnchor: ViewModifier {
    let id: String
    @Environment(\.revealedSetting) private var revealed

    func body(content: Content) -> some View {
        content.background {
            if revealed == id {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(.tint.opacity(0.2))
                    .padding(.horizontal, -6)
                    .padding(.vertical, -4)
                    .transition(.opacity)
            }
        }
    }
}
