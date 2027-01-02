using System.Globalization;
using System.Text;

namespace OpenBoard.Core;

public sealed record SettingEntry(string Id, SettingsTab Pane, string Title, string? Section = null, string Keywords = "")
{
    public const string AgentsSection = "Agents";
    public const string PageFrameSection = "Page frame";
    public const string ShowOnCardsSection = "Show on cards";
    public const string LanesSection = "Lanes";
    public const string BackupsSection = "Backups";
    public const string MoveDataSection = "Move your data";
    public const string StartingSection = "Starting";
    public const string AppIconSection = "App icon";

    public bool IsPane => Id == PaneId(Pane);

    public string Location => Section is null ? Pane.ToString() : $"{Pane} › {Section}";

    public static string PaneId(SettingsTab pane) => $"pane-{AppSettings.RawValue(pane)}";

    public static string PaneGlyph(SettingsTab pane) => pane switch
    {
        SettingsTab.General => "\uE713",
        SettingsTab.Appearance => "\uE790",
        SettingsTab.Sidebar => "\uE89F",
        SettingsTab.Board => "\uE8A1",
        SettingsTab.Connectors => "\uE71B",
        SettingsTab.GitHub => "\uE943",
        SettingsTab.Agents => "\uE99A",
        SettingsTab.Data => "\uE8B7",
        _ => "\uE91B",
    };

    private static string Options<T>(Func<T, string> title) where T : struct, Enum =>
        string.Join(' ', Enum.GetValues<T>().Select(title));

    public static readonly SettingEntry You = new(
        "you", SettingsTab.General, "Your name and picture",
        Keywords: "person people profile me avatar emoji color assignee share");
    public static readonly SettingEntry NotifiesInbox = new(
        SettingKey.NotifiesInbox, SettingsTab.General, "Notify me about my Inbox",
        "notification mention comment answer assigned shared people alert");
    public static readonly SettingEntry MorningReminder = new(
        "morningReminder", SettingsTab.General, "Remind me each morning of what is due",
        "notification due date late overdue today time alarm");
    public static readonly SettingEntry WebImages = new(
        "webImages", SettingsTab.General, "Show images from the web in notes",
        "picture photo load remote internet github privacy address");
    public static readonly SettingEntry Updates = new(
        "updates", SettingsTab.General, "Look for a new version once a day",
        Keywords: "update upgrade release download latest check github");
    public static readonly SettingEntry OpensLinks = new(
        SettingKey.OpensLinks, SettingsTab.General, "Open mugen:// links in Mugen",
        Keywords: "invitation join share project browser register scheme url");
    public static readonly SettingEntry LaunchPage = new(
        SettingKey.LaunchPage, SettingsTab.General, "Open at launch",
        Keywords: "start startup open " + Options<OpenBoard.Core.LaunchPage>(v => v.Title()));
    public static readonly SettingEntry NewTaskPosition = new(
        SettingKey.NewTaskPosition, SettingsTab.General, "Add new tasks to the",
        Keywords: "new work item task position order " + Options<OpenBoard.Core.NewTaskPosition>(v => v.Title()));
    public static readonly SettingEntry QuickAddShortcut = new(
        SettingKey.QuickAddShortcut, SettingsTab.General, "Quick Add from any app",
        Keywords: "global system shortcut hotkey keyboard new task " + Options<OpenBoard.Core.QuickAddShortcut>(v => v.Title()));
    public static readonly SettingEntry TrayIcon = new(
        SettingKey.TrayIcon, SettingsTab.General, "Keep Mugen in the system tray",
        Keywords: "notification area icon clock taskbar background close quit running today");
    public static readonly SettingEntry StartsAtLogin = new(
        "startsAtLogin", SettingsTab.General, "Start Mugen when I sign in to Windows",
        Keywords: "login logon startup boot autostart launch automatically");
    public static readonly SettingEntry ConfirmDeletes = new(
        SettingKey.ConfirmDeletes, SettingsTab.General, "Ask before deleting tasks",
        Keywords: "confirm delete warning alert");
    public static readonly SettingEntry DismissDialogsOnOutsideClick = new(
        SettingKey.DismissDialogsOnOutsideClick, SettingsTab.General, "Close dialogs when clicking outside",
        Keywords: "dismiss backdrop overlays");
    public static readonly SettingEntry CommandPath = new(
        "commandPath", SettingsTab.General, "Add mugen to PATH", AgentsSection,
        Keywords: "cli command terminal mcp agent path");
    public static readonly SettingEntry CopyMcpCommand = new(
        "copyMcpCommand", SettingsTab.General, "Copy MCP command", AgentsSection,
        Keywords: "claude code mcp server agent wsl windows clipboard connect");

    public static readonly SettingEntry Appearance = new(
        SettingKey.Appearance, SettingsTab.Appearance, "App theme",
        Keywords: "appearance mode dark light night system " + Options<AppAppearance>(v => v.Title()));
    public static readonly SettingEntry Accent = new(
        SettingKey.Accent, SettingsTab.Appearance, "Accent color",
        Keywords: "colour highlight tint " + Options<AccentChoice>(v => v.Title()));
    public static readonly SettingEntry Density = new(
        SettingKey.Density, SettingsTab.Appearance, "Card density",
        Keywords: "spacing size " + Options<CardDensity>(v => v.Title()));
    public static readonly SettingEntry TintedOverlays = new(
        SettingKey.TintedOverlays, SettingsTab.Appearance, "Tinted search and menus",
        Keywords: "overlay palette menu experimental appearance");
    public static readonly SettingEntry PageFrame = new(
        SettingKey.PageFrame, SettingsTab.Appearance, "Frame around the page", PageFrameSection,
        Keywords: "border inset card rounded");
    public static readonly SettingEntry PageFrameWidth = new(
        SettingKey.PageFrameWidth, SettingsTab.Appearance, "Frame width", PageFrameSection,
        Keywords: "border size padding inset");
    public static readonly SettingEntry PageCornerRadius = new(
        SettingKey.PageCornerRadius, SettingsTab.Appearance, "Page corners", PageFrameSection,
        Keywords: "radius round rounded");
    public static readonly SettingEntry PageFrameInFullScreen = new(
        SettingKey.PageFrameInFullScreen, SettingsTab.Appearance, "In full screen", PageFrameSection,
        Keywords: "fullscreen " + Options<FullScreenFrame>(v => v.Title()));

    public static readonly SettingEntry SidebarAutoHides = new(
        SettingKey.SidebarAutoHides, SettingsTab.Sidebar, "Show the hidden sidebar when pointing at the left edge",
        Keywords: "peek hover auto hide");
    public static readonly SettingEntry ThemeTint = new(
        SettingKey.ThemeTint, SettingsTab.Sidebar, "Project theme",
        Keywords: "color colour tint gradient " + Options<OpenBoard.Core.ThemeTint>(v => v.Title()));
    public static readonly SettingEntry SwipeBetweenProjects = new(
        SettingKey.SwipeBetweenProjects, SettingsTab.Sidebar, "Switch projects with scrolling",
        Keywords: "swipe touchpad trackpad gesture scroll space");
    public static readonly SettingEntry SidebarShowsPlanning = new(
        SettingKey.SidebarShowsPlanning, SettingsTab.Sidebar, "Show modules and labels",
        Keywords: "planning hide");

    public static readonly SettingEntry CardStyle = new(
        SettingKey.CardStyle, SettingsTab.Board, "Cards",
        Keywords: "card style acrylic glass solid transparent " + Options<OpenBoard.Core.CardStyle>(v => v.Title()));
    public static readonly SettingEntry ShowTaskId = new(
        SettingKey.ShowTaskId, SettingsTab.Board, "Type and ID", ShowOnCardsSection,
        Keywords: "card identifier kind");
    public static readonly SettingEntry ShowPriority = new(
        SettingKey.ShowPriority, SettingsTab.Board, "Priority", ShowOnCardsSection,
        Keywords: "card");
    public static readonly SettingEntry ShowLabels = new(
        SettingKey.ShowLabels, SettingsTab.Board, "Labels", ShowOnCardsSection,
        Keywords: "card tags");
    public static readonly SettingEntry ShowDueDate = new(
        SettingKey.ShowDueDate, SettingsTab.Board, "Due date", ShowOnCardsSection,
        Keywords: "card deadline");
    public static readonly SettingEntry ShowModule = new(
        SettingKey.ShowModule, SettingsTab.Board, "Module", ShowOnCardsSection,
        Keywords: "card");
    public static readonly SettingEntry ShowAssignee = new(
        SettingKey.ShowAssignee, SettingsTab.Board, "Assignee", ShowOnCardsSection,
        Keywords: "card person people picture");
    public static readonly SettingEntry ShowBacklogColumn = new(
        SettingKey.ShowBacklogColumn, SettingsTab.Board, "Show the Backlog as the first Kanban column", LanesSection,
        Keywords: "lane hide");
    public static readonly SettingEntry ShowSubtasks = new(
        SettingKey.ShowSubtasks, SettingsTab.Board, "Subtasks as cards", LanesSection,
        Keywords: "parent child hide board");
    public static readonly SettingEntry DoneDisplay = new(
        SettingKey.DoneDisplay, SettingsTab.Board, "Done lanes", LanesSection,
        Keywords: "finished completed settled minimize collapse rail hide " + Options<OpenBoard.Core.DoneDisplay>(v => v.Title()));
    public static readonly SettingEntry DoneWindow = new(
        SettingKey.DoneWindow, SettingsTab.Board, "Done lanes show", LanesSection,
        Keywords: "finished completed hide old " + Options<OpenBoard.Core.DoneWindow>(v => v.Title()));

    public static readonly SettingEntry DataFile = new(
        "dataFile", SettingsTab.Data, "Data file",
        Keywords: "location path folder sqlite database storage show in explorer");
    public static readonly SettingEntry AutomaticBackups = new(
        SettingKey.AutomaticBackups, SettingsTab.Data, "Back up automatically every day", BackupsSection,
        Keywords: "backup daily");
    public static readonly SettingEntry BackUpAttachments = new(
        SettingKey.BackUpAttachments, SettingsTab.Data, "Include attachments in backups", BackupsSection,
        Keywords: "attached files images copy restore");
    public static readonly SettingEntry LastBackup = new(
        SettingKey.LastBackupAt, SettingsTab.Data, "Last backup", BackupsSection,
        Keywords: "back up now backups show restore");
    public static readonly SettingEntry Transfer = new(
        "transfer", SettingsTab.Data, "Import or export", MoveDataSection,
        Keywords: "json move copy another computer mac migrate");

    public static readonly SettingEntry GitHubAccount = new(
        "gitHubAccount", SettingsTab.GitHub, "Account",
        Keywords: "github sign in out login connect disconnect gh");
    public static readonly SettingEntry GitHubProjects = new(
        "gitHubProjects", SettingsTab.GitHub, "Linked projects",
        Keywords: "github repository repositories issues sync import");

    public static readonly SettingEntry Providers = new("providers", SettingsTab.Agents, "Add Provider", Keywords: "model API key Anthropic Google OpenAI OpenRouter local");
    public static readonly SettingEntry AgentTools = new(
        "agentTools", SettingsTab.Agents, "Agents on this computer",
        Keywords: "ai claude code codex opencode gemini cli installed version command add");
    public static readonly SettingEntry DefaultAgent = new(
        "defaultAgent", SettingsTab.Agents, "Default agent",
        Keywords: "ai claude code codex opencode gemini cli project");
    public static readonly SettingEntry AgentTerminal = new(
        "agentTerminal", SettingsTab.Agents, "Terminal", StartingSection,
        Keywords: "windows terminal wt alacritty wezterm console open agent window");
    public static readonly SettingEntry AgentOffer = new(
        "agentOffer", SettingsTab.Agents, "Offer to start an agent when I move an item to In Progress", StartingSection,
        Keywords: "ask doing automatic ai");

    public static readonly SettingEntry AppIconLook = new(
        SettingKey.AppIconLook, SettingsTab.Icon, "Look", AppIconSection,
        Keywords: "taskbar icon " + Options<OpenBoard.Core.AppIconLook>(v => v.Title()));
    public static readonly SettingEntry AppIcon = new(
        SettingKey.AppIcon, SettingsTab.Icon, "App icon", AppIconSection,
        Keywords: "taskbar style " + Options<AppIconStyle>(v => v.Title()));

    public static readonly IReadOnlyList<SettingEntry> All = Enum.GetValues<SettingsTab>()
        .Select(pane => new SettingEntry(PaneId(pane), pane, $"{pane} Settings",
            Keywords: pane == SettingsTab.Connectors ? "preferences sync integrations add install run" : "preferences"))
        .Concat(new[]
        {
            You, LaunchPage, NewTaskPosition, QuickAddShortcut, TrayIcon, StartsAtLogin, ConfirmDeletes, DismissDialogsOnOutsideClick, NotifiesInbox, MorningReminder, WebImages, Updates, OpensLinks, CommandPath, CopyMcpCommand,
            Appearance, Accent, Density, TintedOverlays, PageFrame, PageFrameWidth, PageCornerRadius, PageFrameInFullScreen,
            SidebarAutoHides, ThemeTint, SwipeBetweenProjects, SidebarShowsPlanning,
            CardStyle, ShowTaskId, ShowPriority, ShowLabels, ShowDueDate, ShowModule, ShowAssignee, ShowBacklogColumn, ShowSubtasks, DoneDisplay, DoneWindow,
            DataFile, AutomaticBackups, BackUpAttachments, LastBackup, Transfer,
            GitHubAccount, GitHubProjects, Providers, AgentTools, DefaultAgent, AgentTerminal, AgentOffer, AppIconLook, AppIcon,
        })
        .ToList();

    /// The id of a connector's row in Settings, or of one of its settings.
    public static string ConnectorId(string connector, string key = "") => $"connector.{connector}.{key}";

    /// The connector an id of `ConnectorId` belongs to.
    public static string? ConnectorOf(string? id) => id?.Split('.') is ["connector", var connector, ..] ? connector : null;

    /// Each installed connector's settings, so search finds "bucket" or "S3 Sync".
    public static IEnumerable<SettingEntry> ForConnectors(IEnumerable<ConnectorInfo> connectors) =>
        connectors.SelectMany(connector => connector.Settings
            .Select(field => new SettingEntry(ConnectorId(connector.Id, field.Key), SettingsTab.Connectors, field.Label,
                connector.Name, $"connector {connector.Name} {field.Help}"))
            .Prepend(new SettingEntry(ConnectorId(connector.Id), SettingsTab.Connectors, connector.Name,
                Keywords: "connector sync integration schedule validate log permissions")));

    public static List<SettingEntry> Matching(string query, IEnumerable<ConnectorInfo>? connectors = null)
    {
        var words = Words(query);
        if (words.Count == 0) return new List<SettingEntry>();
        var found = All.Concat(ForConnectors(connectors ?? Array.Empty<ConnectorInfo>())).Where(entry => Matches(words, $"{entry.Title} {entry.Section ?? ""} {entry.Keywords}")).ToList();
        var inTitle = found.Where(entry => Matches(words, entry.Title)).ToList();
        var inTitleIds = inTitle.Select(entry => entry.Id).ToHashSet();
        return inTitle.Concat(found.Where(entry => !inTitleIds.Contains(entry.Id))).ToList();
    }

    private static bool Matches(IReadOnlyList<string> words, string text)
    {
        var haystack = Words(text);
        return words.All(word => haystack.Any(token => token.StartsWith(word, StringComparison.Ordinal)));
    }

    private static List<string> Words(string text)
    {
        var folded = Fold(text);
        var result = new List<string>();
        var start = -1;
        for (var i = 0; i < folded.Length; i++)
        {
            var isWordChar = char.IsLetterOrDigit(folded[i]);
            if (isWordChar && start < 0) start = i;
            else if (!isWordChar && start >= 0)
            {
                result.Add(folded[start..i]);
                start = -1;
            }
        }
        if (start >= 0) result.Add(folded[start..]);
        return result;
    }

    private static string Fold(string text)
    {
        var decomposed = text.Normalize(NormalizationForm.FormD);
        var builder = new StringBuilder(decomposed.Length);
        foreach (var ch in decomposed)
        {
            if (CharUnicodeInfo.GetUnicodeCategory(ch) != UnicodeCategory.NonSpacingMark)
                builder.Append(char.ToLowerInvariant(ch));
        }
        return builder.ToString();
    }
}
