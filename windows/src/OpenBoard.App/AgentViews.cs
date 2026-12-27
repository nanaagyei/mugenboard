using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using OpenBoard.Core;
using Windows.System;

namespace OpenBoard.App;

/// Small parts the agent screens share.
internal static class AgentParts
{
    public const string Glyph = "\uE99A";

    private static (string Glyph, Brush Brush) Look(AgentRunState state) => state switch
    {
        AgentRunState.Starting => ("\uE916", Ui.TextSecondary),
        AgentRunState.Working => (Glyph, Ui.TextSecondary),
        AgentRunState.Waiting => ("\uE9CE", Ui.Caution),
        AgentRunState.Review => ("\uE9D5", Ui.Success),
        AgentRunState.Done => ("\uE73E", Ui.TextSecondary),
        AgentRunState.Stopped => ("\uE71A", Ui.TextSecondary),
        _ => ("\uE7BA", Ui.Caution),
    };

    private static Brush Tint(AgentCheckSummary checks) => checks switch
    {
        AgentCheckSummary.Held or AgentCheckSummary.Failed => Ui.Caution,
        AgentCheckSummary.Passed => Ui.Success,
        _ => Ui.TextSecondary,
    };

    public static FontIcon Icon(AgentCheckState state) => state switch
    {
        AgentCheckState.Waiting => Ui.Icon("\uEA3A", 13, Ui.TextSecondary),
        AgentCheckState.Running => Ui.Icon("\uE916", 13, Ui.TextSecondary),
        AgentCheckState.Passed => Ui.Icon("\uE73E", 13, Ui.Success),
        _ => Ui.Icon("\uE7BA", 13, Ui.Caution),
    };

    /// The run on a card or in a list, or nothing when there is nothing to say about it.
    public static Border? Chip(AgentRun? run)
    {
        if (run is null) return null;
        var (glyph, brush) = Look(run.State);
        var text = run.Chip(DateTimeOffset.Now);
        return Parts.Chip(Ui.Icon(glyph, 11, brush), text, run.NeedsYou && run.State != AgentRunState.Review ? Ui.Caution : null,
            $"{run.State.Title()}, started {Started(run)}", maxTextWidth: 220).Id("agent-run-chip", $"Agent {text}");
    }

    /// How far a run is, and how its checks went.
    public static StackPanel Status(AgentRun run)
    {
        var (glyph, brush) = Look(run.State);
        return Ui.Row(10,
            run.Checks.Title() is { } checks ? Ui.Text(checks, 12, null, Tint(run.Checks)) : null,
            Ui.Row(5, Ui.Icon(glyph, 12, brush), Ui.Text(run.State.Title(), 12, Microsoft.UI.Text.FontWeights.SemiBold).Id($"agent-run-state-{run.State.ToString().ToLowerInvariant()}")));
    }

    public static string Started(AgentRun run) => run.Start.LocalDateTime.ToString("g", System.Globalization.CultureInfo.CurrentCulture);

    /// Review, Resume, Stop, and its folder.
    public static StackPanel Actions(AppModel model, AgentRun run)
    {
        var row = Ui.Row(6);
        if (run.State == AgentRunState.Review)
            row.Children.Add(Ui.Button("Review…", () => model.RunBeingReviewed = run, accent: true)
                .Tip("Look at what it changed, then accept it, ask for changes, or discard it").Id("agent-review"));
        else if (run.CanResume)
        {
            var resume = Ui.Button("Resume", () => _ = model.ResumeAgent(run))
                .Tip("Open a terminal where the agent goes on with the same session").Id("agent-resume");
            resume.IsEnabled = !model.Agents.Resuming.Contains(run.Id);
            row.Children.Add(resume);
        }
        if (run.IsRunning) row.Children.Add(Ui.Button("Stop…", () => model.RunBeingStopped = run).Id("agent-stop"));
        if (run.HasFolder) row.Children.Add(OpenFolder(run.Folder));
        return row;
    }

    public static Button OpenFolder(string folder) =>
        Ui.IconButton("\uE838", $"Open its folder, {folder}", () => Explorer.Open(folder), 14).Id("agent-folder");

    public static Grid Problem(string text) => Ui.Columns("auto,*",
        Ui.Icon("\uE7BA", 16, Ui.Caution).Margin(0, 0, 10, 0).Align(vertical: VerticalAlignment.Top),
        Ui.Text(text, 14, wrap: true).Id("agent-problem"));

    /// Every agent, under a first choice for none of them.
    public static ComboBox Picker(string? none, IEnumerable<AgentProfile> profiles, string? selected, Action<string?> pick, string id)
    {
        var box = new ComboBox { MinWidth = 200 }.Id(id, "Agent");
        if (none is not null) box.Items.Add(new ComboBoxItem { Content = none });
        foreach (var profile in profiles) box.Items.Add(new ComboBoxItem { Content = profile.Name, Tag = profile.Id });
        box.SelectedItem = box.Items.OfType<ComboBoxItem>().FirstOrDefault(item => (string?)item.Tag == selected) ?? box.Items.FirstOrDefault();
        box.SelectionChanged += (_, _) => pick((box.SelectedItem as ComboBoxItem)?.Tag as string);
        return box;
    }

    /// A text box that hands over what was typed when it loses the focus or its screen closes.
    public static TextBox Field(string saved, string hint, bool lines, Action<string> save, string id, string name)
    {
        var box = new TextBox
        {
            PlaceholderText = hint, AcceptsReturn = lines, TextWrapping = lines ? TextWrapping.Wrap : TextWrapping.NoWrap,
            MinHeight = lines ? 64 : 32, MaxHeight = lines ? 160 : double.PositiveInfinity,
        }.Id(id, name);
        box.Text = saved;
        // The box turns line breaks into its own.
        var kept = box.Text;
        void Save()
        {
            if (box.Text == kept) return;
            kept = box.Text;
            save(kept);
        }
        var isComposing = Ui.TrackComposition(box);
        box.LostFocus += (_, _) => Save();
        box.Unloaded += (_, _) => Save();
        box.KeyDown += (_, e) =>
        {
            if (lines || e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            if (!isComposing()) Save();
        };
        return box;
    }
}

/// Settings › Agents: what is installed, and commands of the person's own.
internal sealed partial class AgentToolsView : UserControl
{
    private readonly AgentsModel agents;

    public AgentToolsView(AgentsModel agents)
    {
        this.agents = agents;
        IsTabStop = false;
        Draw();
        Loaded += (_, _) =>
        {
            agents.Changed += Draw;
            _ = agents.Look(again: false);
        };
        Unloaded += (_, _) => agents.Changed -= Draw;
    }

    private void Draw()
    {
        var column = Ui.Column(14);
        if (agents.Problem is { } problem) column.Children.Add(AgentParts.Problem(problem));
        foreach (var tool in agents.Tools) column.Children.Add(Row(tool));
        if (agents.Tools.Count == 0 && agents.IsLooking) column.Children.Add(GitHubParts.Waiting("Looking for agents…"));
        var again = Ui.Button("Look Again", () => _ = agents.Look(again: true)).Id("agents-look-again");
        again.IsEnabled = !agents.IsLooking;
        column.Children.Add(Ui.Row(8, Ui.Button("Add Command…", () => _ = Add()).Id("agents-add"), again,
            agents.IsLooking ? new ProgressRing { Width = 16, Height = 16, IsActive = true } : null));
        Content = column;
    }

    private Grid Row(AgentTool tool)
    {
        var (glyph, brush) = tool.State switch
        {
            AgentToolState.Installed => ("\uE73E", Ui.Success),
            AgentToolState.Missing => ("\uE738", Ui.TextTertiary),
            _ => ("\uE7BA", Ui.Caution),
        };
        var path = tool.State == AgentToolState.Missing ? null : Ui.Text(tool.Program, 12, null, Ui.TextSecondary).Tip(tool.Program);
        return Ui.Columns("auto,*,auto",
            Ui.Icon(glyph, 16, brush).Margin(0, 2, 12, 0).Align(vertical: VerticalAlignment.Top),
            Ui.Column(2, Ui.Text(tool.Name),
                Ui.Text(tool.Status, 12, null, tool.State == AgentToolState.NotWorking ? Ui.Caution : Ui.TextSecondary, wrap: true).Id($"agent-tool-{tool.Id}"),
                path),
            tool.IsCustom ? Ui.Button("Remove…", () => _ = Remove(tool)).Margin(12, 0, 0, 0).Id($"agent-remove-{tool.Id}") : null);
    }

    private async Task Remove(AgentTool tool)
    {
        var question = Dialogs.Confirmation($"Remove {tool.Name}?",
            "Projects that use it go back to the default. The program itself stays.", "Remove", destructive: true);
        if (await Dialogs.ShowOver(this, question) == ContentDialogResult.Primary) agents.Remove(tool);
    }

    private async Task Add()
    {
        if (await Dialogs.ShowOver(this, AgentDialogs.Add(agents)) == ContentDialogResult.Primary) await agents.Look(again: false);
    }
}

/// Settings › Agents: the agent of projects that don't choose one. The names change as commands are added.
internal sealed partial class DefaultAgentView : UserControl
{
    private readonly AgentsModel agents;
    private string drawn = "";

    public DefaultAgentView(AgentsModel agents)
    {
        this.agents = agents;
        IsTabStop = false;
        Draw();
        Loaded += (_, _) => agents.Changed += Draw;
        Unloaded += (_, _) => agents.Changed -= Draw;
    }

    private void Draw()
    {
        var now = agents.DefaultId + "|" + string.Join('|', agents.Profiles.Select(profile => profile.Id + profile.Name));
        if (now == drawn) return;
        drawn = now;
        Content = AgentParts.Picker("None", agents.Profiles, agents.DefaultId, agents.SetDefault, "setting-default-agent");
    }
}

/// The agent part of Project Settings. It saves at once: these are this computer's choices, not the
/// project's.
internal sealed partial class ProjectAgentView : UserControl
{
    private readonly TextBlock problem = Ui.Text("", 13, null, Ui.Critical, wrap: true).Id("project-agent-problem");

    public ProjectAgentView(AgentsModel agents, string projectId)
    {
        IsTabStop = false;
        problem.Visibility = Visibility.Collapsed;
        agents.Reload();
        string? agent = null;
        string lines = "", checks = "";
        Try(() => (agent, lines, checks) = (agents.AgentOf(projectId), agents.BriefLines(projectId), agents.Checks(projectId)));
        var picker = AgentParts.Picker($"Default ({agents.Name(agents.DefaultId) ?? "none"})", agents.Profiles, agent,
            id => Try(() => agents.SetAgent(projectId, id)), "project-agent");
        var brief = AgentParts.Field(lines, "What every agent here should know", true,
            text => Try(() => agents.SetBriefLines(projectId, text)), "project-agent-lines", "Lines for the brief");
        brief.Header = "Lines for the brief";
        var commands = AgentParts.Field(checks, "cargo test", true,
            text => Try(() => agents.SetChecks(projectId, text)), "project-agent-checks", "Checks");
        commands.Header = Ui.FieldName("Checks");
        commands.FontFamily = Ui.Mono;
        commands.IsSpellCheckEnabled = false;
        ToolTipService.SetToolTip(commands, "Commands that check an agent’s work, one per line. They run in the branch’s folder when an agent says it’s finished, for up to 10 minutes each.");
        Content = Ui.Column(10, picker, brief, commands, problem,
            Ui.Text("The AI tool this project uses, what you add to every brief, and the commands that check its work, one per line. All stay on this computer. Settings › Agents shows what is installed.",
                12, null, Ui.TextSecondary, wrap: true));
    }

    private void Try(Action work)
    {
        string? message = null;
        try { work(); }
        catch (CoreException error) { message = error.UserMessage; }
        problem.Text = message ?? "";
        problem.Visibility = message is null ? Visibility.Collapsed : Visibility.Visible;
    }
}
