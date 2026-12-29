using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using OpenBoard.Core;

namespace OpenBoard.App;

/// The queue of tasks for agents: its part of the Agents page, the line with Stop All while its agents
/// work, and the dialog where the person reads what they add. The core decides what runs next.
internal static class QueueParts
{
    public const string Glyph = "\uE8FD";

    private static (string Glyph, Brush Brush) Look(AgentQueueState state) => state switch
    {
        AgentQueueState.Working or AgentQueueState.Checking => (AgentParts.Glyph, Ui.TextSecondary),
        AgentQueueState.Review => ("\uE9D5", Ui.Success),
        AgentQueueState.NeedsYou => ("\uE7BA", Ui.Caution),
        _ => ("\uE916", Ui.TextSecondary),
    };

    private static Button StopAll(AppModel model, string id)
    {
        var button = Ui.Button(model.Agents.IsStoppingQueue ? "Stopping…" : "Stop All", () => _ = model.StopQueue())
            .Tip("Ends every agent of the queue and what it started, and pauses the queue. Each keeps its branch.").Id(id, "Stop All");
        button.IsEnabled = !model.Agents.IsStoppingQueue;
        return button;
    }

    /// In the sidebar as long as an agent of the queue works, so Stop All is always there. Over the page's
    /// corner while the sidebar is hidden.
    public static FrameworkElement? Line(AppModel model, Brush ink, string id)
    {
        var count = model.Agents.Queue.AtWork;
        if (count == 0) return null;
        var text = Ui.Text(count == 1 ? "1 agent at work" : $"{count} agents at work", 13, FontWeights.SemiBold, ink, wrap: true);
        text.VerticalAlignment = VerticalAlignment.Center;
        return Ui.Columns("auto,*,auto", Ui.Icon(AgentParts.Glyph, 14, ink).Margin(12, 0, 8, 0), text,
            StopAll(model, id).Margin(12, 8, 8, 8));
    }

    /// The queue on the Agents page. While it's empty, how to fill it.
    public static Border Block(AppModel model, IReadOnlyDictionary<string, TaskItem> tasks)
    {
        var queue = model.Agents.Queue;
        var list = Ui.Column(0, Ui.Row(8, Ui.Icon(Glyph, 14, Ui.TextSecondary), Ui.BodyStrong("Queue").Id("agents-queue")).Margin(0, 0, 0, 4));
        if (queue.Items.Count == 0)
        {
            list.Children.Add(Ui.Text("Line up work items, and agents work through them while you do something else. Choose Add to Queue on a work item or a module.",
                13, null, Ui.TextSecondary, wrap: true));
            return Ui.Card(list);
        }
        var go = queue.IsGoing
            ? Ui.Button("Pause", model.GoOrPauseQueue).Tip("Starts nothing new. Agents at work go on.").Id("queue-pause")
            : Ui.Button("Go", model.GoOrPauseQueue, accent: true).Tip("Starts agents in this order, each in a terminal").Id("queue-go");
        list.Children.Add(Ui.Columns("*,auto",
            Ui.Column(2, Ui.Text(queue.Status, 14, FontWeights.SemiBold, wrap: true).Id("queue-status"), Ui.Text(queue.LimitsText, 12, null, Ui.TextSecondary, wrap: true)),
            Ui.Row(6, go, queue.AtWork > 0 ? StopAll(model, "queue-stop-all") : null,
                Ui.IconButton("\uE9E9", "Limits…", () => model.IsSettingQueueLimits = true, 14).Id("queue-limits"))
                .Margin(12, 0, 0, 0).Align(vertical: VerticalAlignment.Center)).Margin(0, 4, 0, 4));
        if (!queue.IsGoing) list.Children.Add(Ui.Text(Notice(model), 12, null, Ui.TextSecondary, wrap: true).Margin(0, 0, 0, 4));
        for (var at = 0; at < queue.Items.Count; at++)
        {
            // Items that were archived, or whose project was, have no place to open.
            if (!tasks.TryGetValue(queue.Items[at].TaskId, out var task)) continue;
            list.Children.Add(new Border { Height = 1, Background = Ui.Divider });
            list.Children.Add(Row(model, at, queue.Items[at], task));
        }
        return Ui.Card(list);
    }

    private static string Notice(AppModel model)
    {
        try { return model.Agents.QueueNotice(); }
        catch (CoreException error) { return error.UserMessage; }
    }

    private static Grid Row(AppModel model, int at, AgentQueueItem item, TaskItem task)
    {
        var id = model.Identifier(task);
        var agent = model.Agents.Name(item.Agent) ?? item.Agent;
        var words = Ui.Column(3,
            Ui.Columns("auto,*", Ui.Text(id, 12, FontWeights.Medium, Ui.TextSecondary).Margin(0, 0, 8, 0), Ui.BodyStrong(task.Title)),
            Ui.Text(item.Why.Length == 0 ? agent : $"{agent} · {item.Why}", 13, null, Ui.TextSecondary, wrap: true),
            item.Warning.Length == 0 ? null : Ui.Text(item.Warning, 13, null, Ui.Caution, wrap: true));
        var open = Ui.Subtle(words, () => model.OpenRuns(task)).Id($"queue-item-{id}", $"{at + 1}, {id} {task.Title}");
        var (glyph, brush) = Look(item.State);
        var state = Ui.Row(5, Ui.Icon(glyph, 12, brush), Ui.Text(item.Title, 12, FontWeights.SemiBold).Id($"queue-state-{id}"));
        var actions = Ui.Row(6);
        if (!item.IsActive && model.RunToReview(task) is { } run)
            actions.Children.Add(Ui.Button("Review…", () => model.RunBeingReviewed = run).Id($"queue-review-{id}"));
        if (Places(model, at, item, task) is { Items.Count: > 0 } menu)
        {
            var more = Ui.IconButton("\uE712", "Place in the queue", () => { }, 14).Id($"queue-menu-{id}", $"Place of {id} in the queue");
            more.Flyout = menu;
            actions.Children.Add(more);
        }
        return Ui.Columns("28,*,auto,auto", Ui.Text($"{at + 1}", 12, null, Ui.TextSecondary).Align(vertical: VerticalAlignment.Center), open,
            state.Margin(12, 0, 0, 0).Align(vertical: VerticalAlignment.Center),
            actions.Margin(12, 0, 0, 0).Align(vertical: VerticalAlignment.Center)).Margin(0, 6, 0, 6);
    }

    private static MenuFlyout Places(AppModel model, int at, AgentQueueItem item, TaskItem task)
    {
        var last = model.Agents.Queue.Items.Count - 1;
        MenuFlyoutItem To(string text, int place, string id) =>
            Ui.Item(text, () => model.Attempt(() => model.Agents.MoveInQueue(task.Id, place)), id: id);
        return Ui.Menu(
            item.State == AgentQueueState.NeedsYou && model.CanQueue(task)
                ? Ui.Item("Add Again…", () => model.TasksBeingQueued = new[] { task }, id: "queue-add-again") : null,
            at > 0 ? To("Move Up", at - 1, "queue-move-up") : null,
            at < last ? To("Move Down", at + 1, "queue-move-down") : null,
            at > 1 ? To("Move to Top", 0, "queue-move-top") : null,
            item.IsActive ? null : Ui.Item("Remove from Queue", () => model.Attempt(() => model.Agents.RemoveFromQueue(task.Id)), id: "queue-remove"));
    }

    /// Shows what the agent will read of each item, and adds them all. They are of one project.
    public static ContentDialog Add(AppModel model, IReadOnlyList<TaskItem> tasks)
    {
        var agents = model.Agents;
        var task = tasks[0];
        var agent = "";
        var isClosed = false;
        var asked = 0;
        // Set once every control is there.
        Action write = () => { };
        var status = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        agents.Reload();
        try { agent = agents.Suggested(task.ProjectId) ?? agents.Profiles.FirstOrDefault()?.Id ?? ""; }
        catch (CoreException error) { status.Content = AgentParts.Problem(error.UserMessage); }
        var picker = AgentParts.Picker(null, agents.Profiles, agent, id =>
        {
            agent = id ?? "";
            write();
        }, "queue-agent");
        picker.Header = "Agent";
        ComboBox? which = null;
        if (tasks.Count > 1)
        {
            which = new ComboBox { Header = "Item", HorizontalAlignment = HorizontalAlignment.Stretch, Margin = new Thickness(12, 0, 0, 0) }.Id("queue-which", "Item");
            foreach (var one in tasks) which.Items.Add(new ComboBoxItem { Content = $"{model.Identifier(one)}: {one.Title}" });
            which.SelectedIndex = 0;
            which.SelectionChanged += (_, _) =>
            {
                task = tasks[Math.Max(0, which.SelectedIndex)];
                write();
            };
        }
        var brief = Ui.Text("", 13, wrap: true).Id("queue-brief");
        brief.IsTextSelectionEnabled = true;
        brief.TextTrimming = TextTrimming.None;
        var shown = new Border
        {
            Child = new ScrollViewer { Content = brief, Padding = new Thickness(12, 10, 12, 10), Height = 220 },
            Background = Ui.CardBackgroundSecondary, BorderBrush = Ui.CardStroke, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(4),
        };
        var content = Ui.Column(12, Ui.Columns("auto,*", picker, which),
            Ui.BodyStrong("What the agent will read"), shown,
            Ui.Text("Read it now: other people may have written parts of it, and you won’t be asked again. An item whose text changes after this waits until you add it again.",
                12, null, Ui.TextSecondary, wrap: true),
            Ui.Text(Notice(model), 12, null, Ui.TextSecondary, wrap: true),
            status);
        content.Width = 600;
        var dialog = new ContentDialog
        {
            Title = tasks.Count == 1 ? $"Add {model.Identifier(task)} to the Queue" : $"Add {tasks.Count} Work Items to the Queue",
            Content = content,
            PrimaryButtonText = "Add to Queue",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = false,
        }.Id("queue-add");
        dialog.Resources["ContentDialogMaxWidth"] = 720.0;
        dialog.Resources["ContentDialogMaxHeight"] = 800.0;
        dialog.Closed += (_, _) => isClosed = true;
        dialog.PrimaryButtonClick += (sender, e) =>
        {
            try { agents.AddToQueue(tasks.Select(one => one.Id), agent); }
            catch (CoreException error)
            {
                e.Cancel = true;
                status.Content = AgentParts.Problem(error.UserMessage);
                return;
            }
            model.Destination = Destination.Agents;
        };
        write = () => _ = Write();
        write();
        return dialog;

        async Task Write()
        {
            var round = ++asked;
            dialog.IsPrimaryButtonEnabled = false;
            if (agent.Length == 0) return;
            string? text = null, problem = null;
            try { text = await agents.Brief(task.Id, agent, model.GitHub.SuggestedBranch(task.Id)); }
            catch (CoreException error) { problem = error.UserMessage; }
            if (round != asked || isClosed) return;
            brief.Text = text ?? "";
            status.Content = problem is null ? null : AgentParts.Problem(problem);
            dialog.IsPrimaryButtonEnabled = text is not null;
        }
    }

    public static ContentDialog Limits(AppModel model)
    {
        var now = model.Agents.Queue.Limits;
        var problem = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        NumberBox Number(string label, int value, int least, int most, int step, string id) => new NumberBox
        {
            Header = label, Value = value, Minimum = least, Maximum = most, SmallChange = step,
            SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline, ValidationMode = NumberBoxValidationMode.InvalidInputOverwritten,
        }.Id(id, label);
        var atOnce = Number("Agents at once", now.AtOnce, 1, 8, 1, "queue-limit-at-once");
        var minutes = Number("Minutes for each", now.Minutes, 5, 720, 5, "queue-limit-minutes");
        var tries = Number("More tries when the checks fail", now.Tries, 0, 5, 1, "queue-limit-tries");
        var content = Ui.Column(12, atOnce, minutes, tries,
            Ui.Text("An agent that takes longer is stopped, one that waits for your answer too. Its item then says that it needs you, and the next one starts.",
                12, null, Ui.TextSecondary, wrap: true), problem);
        content.Width = 380;
        var dialog = new ContentDialog
        {
            Title = "Limits of the Queue", Content = content, PrimaryButtonText = "Save", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary,
        }.Id("queue-limits-dialog");
        dialog.PrimaryButtonClick += (_, e) =>
        {
            // An emptied box has no number; what was there stays.
            static int Of(NumberBox box, int before) => double.IsNaN(box.Value) ? before : (int)Math.Round(box.Value);
            try
            {
                model.Agents.SetQueueLimits(new AgentQueueLimits { AtOnce = Of(atOnce, now.AtOnce), Minutes = Of(minutes, now.Minutes), Tries = Of(tries, now.Tries) });
            }
            catch (CoreException error)
            {
                e.Cancel = true;
                problem.Content = AgentParts.Problem(error.UserMessage);
            }
        };
        return dialog;
    }
}
