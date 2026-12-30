using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

/// Every agent started on this computer, in every project, with those that wait for the person on top.
public sealed class AgentsView
{
    private readonly MainWindow shell;
    private readonly ScrollViewer scroll = new() { HorizontalScrollMode = ScrollMode.Disabled };
    private readonly ContentControl host = new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch, IsTabStop = false,
    };
    private string? drawn;

    public FrameworkElement Element => host;
    private AppModel Model => shell.Model;

    public AgentsView(MainWindow shell)
    {
        this.shell = shell;
        host.Id("agents-page");
    }

    public void Render()
    {
        // Items that were archived, or whose project was, have no place to open.
        var tasks = Model.Tasks.ToDictionary(task => task.Id, StringComparer.Ordinal);
        var rows = Model.Agents.Runs.Where(run => tasks.ContainsKey(run.TaskId)).Select(run => (Run: run, Task: tasks[run.TaskId])).ToList();
        // A redraw takes the focus away, so only when something shows differently.
        var queue = Model.Agents.Queue;
        AgentUsage? usage = null;
        var problem = "";
        try { usage = Model.Usage(); }
        catch (CoreException error) { problem = error.UserMessage; }
        var now = $"{Ui.IsDark}|{Ui.AccentColor}|{problem}{Json.Write(usage)}|{string.Join('|', Model.Agents.Resuming)}|{Model.Agents.IsStoppingQueue}|{Json.Write(queue)}|"
            + string.Concat(queue.Items.Select(item => tasks.GetValueOrDefault(item.TaskId)).OfType<TaskItem>().Select(task => $"{Model.Identifier(task)}{task.Title}|"))
            + string.Join('|', rows.Select(row => $"{row.Run}{Model.Identifier(row.Task)}{row.Task.Title}{When(row.Run)}"));
        if (now == drawn) return;
        drawn = now;
        if (rows.Count == 0 && queue.Items.Count == 0 && usage is { ByProject.Count: 0, Limits: { Tokens: null, Hours: null } })
        {
            host.Content = Ui.Unavailable(AgentParts.Glyph, "No Agents Yet",
                "Choose Start with Agent on a work item, or Add to Queue to line up several. Every start shows here, on this computer only.").Id("agents-empty");
            return;
        }
        var column = Ui.Column(20, Ui.Column(4, Ui.Title("Agents").Id("agents-title"),
            Ui.Text("Agents you started on this computer. Nobody else sees this list.", 14, null, Ui.TextSecondary)));
        column.Children.Add(QueueParts.Block(Model, tasks));
        column.Children.Add(UsageParts.Block(Model, usage, problem));
        void Section(string title, string glyph, string id, Func<AgentRun, bool> belongs)
        {
            var own = rows.Where(row => belongs(row.Run)).ToList();
            if (own.Count == 0) return;
            var list = Ui.Column(0, Ui.Row(8, Ui.Icon(glyph, 14, Ui.TextSecondary), Ui.BodyStrong(title).Id(id),
                Ui.Caption($"{own.Count}", Ui.TextTertiary)).Margin(0, 0, 0, 4));
            foreach (var (run, task) in own)
            {
                if (list.Children.Count > 1) list.Children.Add(new Border { Height = 1, Background = Ui.Divider });
                list.Children.Add(Row(run, task));
            }
            column.Children.Add(Ui.Card(list));
        }
        Section("Waiting for You", "\uE9CE", "agents-waiting", run => run.NeedsYou);
        Section("At Work", AgentParts.Glyph, "agents-working", run => !run.NeedsYou && run.IsAtWork);
        Section("Earlier", "\uE81C", "agents-earlier", run => !run.NeedsYou && !run.IsAtWork);
        column.Padding = new Thickness(32, 28, 32, 32);
        column.MaxWidth = 1100;
        column.HorizontalAlignment = HorizontalAlignment.Left;
        // Left-aligned, the column would be only as wide as its longest line.
        column.SetBinding(FrameworkElement.WidthProperty, new Microsoft.UI.Xaml.Data.Binding { Source = scroll, Path = new PropertyPath("ViewportWidth") });
        scroll.Content = column;
        host.Content = scroll;
    }

    private string When(AgentRun run)
    {
        var agent = Model.Agents.Name(run.Agent) ?? run.Agent;
        var length = run.Length(DateTimeOffset.Now);
        if (run.IsRunning && length is not null) return $"{agent} · at it for {length}";
        var started = $"{agent} · {AgentParts.Started(run)}";
        return length is null ? started : $"{started} · ran {length}";
    }

    private Grid Row(AgentRun run, TaskItem task)
    {
        var gist = run.Gist.Length == 0 ? null : Ui.Text(run.Gist, 13, wrap: true);
        if (gist is not null) gist.MaxLines = 3;
        var words = Ui.Column(3,
            Ui.Columns("auto,*", Ui.Text(Model.Identifier(task), 12, FontWeights.Medium, Ui.TextSecondary).Margin(0, 0, 8, 0), Ui.BodyStrong(task.Title)),
            gist, Ui.Caption(When(run)));
        var open = Ui.Subtle(words, () => Model.OpenRuns(task)).Tip("Show its runs").Id($"agent-run-{Model.Identifier(task)}", $"{Model.Identifier(task)} {task.Title}");
        return Ui.Columns("*,auto,auto", open, AgentParts.Status(run).Margin(12, 0, 0, 0).Align(vertical: VerticalAlignment.Center),
            AgentParts.Actions(Model, run).Margin(12, 0, 0, 0).Align(vertical: VerticalAlignment.Center)).Margin(0, 6, 0, 6);
    }
}

/// The task panel's Runs tab: every start of an agent on the item, newest first.
internal sealed class TaskRunsView
{
    /// Longer lists end with how many more there are; the folder has them all.
    private const int MaxFiles = 40;

    private readonly MainWindow shell;
    private readonly StackPanel column = new() { Spacing = 8, Padding = new Thickness(0, 10, 0, 16) };
    /// The changed files of each run, or why they can't be read, for the run as it was then.
    private readonly Dictionary<string, (AgentRun Run, List<AgentRunFile>? Files, string? Problem)> files = new();
    private readonly HashSet<string> openLists = new();
    private string? drawn;

    public ScrollViewer Element { get; }
    private AppModel Model => shell.Model;

    public TaskRunsView(MainWindow shell)
    {
        this.shell = shell;
        Element = new ScrollViewer { HorizontalScrollMode = ScrollMode.Disabled, Content = column }.Id("panel-runs", "Runs");
    }

    public void Render(TaskItem task)
    {
        var runs = Model.Agents.RunsOn(task.Id);
        var now = $"{task.Id}|{Ui.IsDark}|{string.Join('|', Model.Agents.Resuming)}|{string.Join('|', runs)}";
        if (now == drawn) return;
        drawn = now;
        column.Children.Clear();
        foreach (var run in runs) column.Children.Add(Card(run, task));
    }

    private Border Card(AgentRun run, TaskItem task)
    {
        var branch = Ui.Text(run.Branch, 12).Tip(run.Branch);
        branch.FontFamily = Ui.Mono;
        var length = run.IsRunning ? null : run.Length(DateTimeOffset.Now);
        var changes = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        var content = Ui.Column(8,
            Ui.Columns("*,auto", Ui.BodyStrong(Model.Agents.Name(run.Agent) ?? run.Agent), AgentParts.Status(run)),
            Ui.Caption(length is null ? $"Started {AgentParts.Started(run)}" : $"Started {AgentParts.Started(run)}, ran {length}"),
            run.Usage.Length == 0 ? null : Ui.Caption(run.Usage).Id("agent-run-usage"),
            branch,
            run.Words.Length == 0 ? null : MarkdownEditor.Shown(shell, run.Words, task.Id),
            changes,
            AgentParts.Actions(Model, run));
        _ = Changes(run, changes);
        return Ui.Card(content, 12);
    }

    private async Task Changes(AgentRun run, ContentControl host)
    {
        if (!run.HasFolder) return;
        if (!files.TryGetValue(run.Id, out var found) || found.Run != run)
        {
            // What was there stays until the new list came.
            if (found.Run is not null) Show(found.Files, found.Problem);
            try { found = (run, await Model.Agents.Files(run), null); }
            catch (CoreException error) { found = (run, null, error.UserMessage); }
            files[run.Id] = found;
        }
        Show(found.Files, found.Problem);

        void Show(List<AgentRunFile>? all, string? problem)
        {
            if (all is null || all.Count == 0)
            {
                host.Content = Ui.Text(problem ?? "No files changed", 12, null, Ui.TextSecondary, wrap: true);
                return;
            }
            var list = Ui.Column(4);
            foreach (var file in all.Take(MaxFiles))
                list.Children.Add(Ui.Columns("*,auto", Ui.Text(file.Path, 12).Tip(file.Path), Ui.Text(file.Change.ToString(), 12, null, Ui.TextSecondary).Margin(8, 0, 0, 0)));
            if (all.Count > MaxFiles) list.Children.Add(Ui.Text($"and {all.Count - MaxFiles} more", 12, null, Ui.TextSecondary));
            var expander = new Expander
            {
                Header = Ui.Text(all.Count == 1 ? "1 file changed" : $"{all.Count} files changed", 13),
                Content = list,
                IsExpanded = openLists.Contains(run.Id),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
            }.Id("agent-run-files");
            expander.Expanding += (_, _) => openLists.Add(run.Id);
            expander.Collapsed += (_, _) => openLists.Remove(run.Id);
            host.Content = expander;
        }
    }
}
