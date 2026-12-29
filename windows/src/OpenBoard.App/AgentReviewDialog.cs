using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

/// Looking at what an agent did once it says it's finished: its summary, the project's checks, and the
/// changed lines of each file. Then Accept, Ask for Changes, or Discard.
internal sealed class AgentReviewDialog
{
    /// What the bottom of the dialog asks for.
    private enum Step { Looking, Committing, Asking }

    /// The least height for the changed files and their lines.
    private const double MinBody = 200;

    private readonly MainWindow shell;
    private readonly AppModel model;
    private readonly AgentRun run;
    private readonly ContentDialog dialog;
    private readonly ContentControl changes = Host();
    private readonly ContentControl checks = Host();
    private readonly ContentControl body = Host();
    private readonly ContentControl bottom = Host();
    private readonly ContentControl problem = Host();
    private readonly ContentControl lines = Host();
    private readonly TextBox message = Editor("review-message", "Commit message");
    private readonly TextBox comment = Editor("review-comment", "What should change");
    private readonly HashSet<int> openChecks = new();
    private AgentReview? review;
    private Step step = Step.Looking;
    /// The changes of the task as they were put into the comment, which the person may have edited since.
    private string prefilled = "";
    private string? path;
    private string? doing;
    private bool isChecking;
    private bool isClosed;
    private int linesAsked;

    private static ContentControl Host() => new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch, IsTabStop = false,
    };

    private static TextBox Editor(string id, string name) =>
        new TextBox { AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, Height = 96 }.Id(id, name);

    private AgentReviewDialog(MainWindow shell, AgentRun run)
    {
        this.shell = shell;
        this.run = run;
        model = shell.Model;
        var task = model.Tasks.FirstOrDefault(item => item.Id == run.TaskId);
        dialog = new ContentDialog
        {
            Title = task is null ? "Review" : $"Review {model.Identifier(task)}: {task.Title}",
            Tag = (Func<bool>)(() => step == Step.Looking && doing is null),
        }.Id("agent-review-dialog");
        dialog.Resources["ContentDialogMaxWidth"] = 1040.0;
        dialog.Resources["ContentDialogMaxHeight"] = 940.0;
        var branch = Ui.Text(run.Branch, 12, null, Ui.TextSecondary).Tip(run.Branch);
        branch.FontFamily = Ui.Mono;
        body.Content = GitHubParts.Waiting("Looking at what changed…");
        var summary = run.Summary.Length == 0 ? null : new ScrollViewer { Content = MarkdownEditor.Shown(shell, run.Summary, run.TaskId), MaxHeight = 150 };
        // In a small window this scrolls, so the comment, the message, and Discard below keep their room.
        var above = Ui.Column(10, summary, changes, checks);
        var middle = new ScrollViewer { Content = Ui.Column(10, above, body) };
        void Fit() => body.Height = Math.Max(MinBody, middle.ActualHeight - above.ActualHeight - 10);
        middle.SizeChanged += (_, _) => Fit();
        above.SizeChanged += (_, _) => Fit();
        var content = Ui.Rows("auto,*,auto,auto",
            Ui.Columns("*,auto", branch, AgentParts.OpenFolder(run.Folder)), middle, problem, bottom);
        content.RowSpacing = 10;
        // As much of the window as there is, so the lines have room.
        content.Width = Math.Clamp(shell.Root.ActualWidth - 120, 460, 940);
        content.Height = Math.Clamp(shell.Root.ActualHeight - 260, 320, 700);
        dialog.Content = content;
        dialog.PrimaryButtonClick += (sender, e) =>
        {
            // The dialog stays until the work went well.
            e.Cancel = true;
            if (step == Step.Committing) Accept(message.Text);
            else if (step == Step.Asking) _ = Decide("Opening the agent…", () => model.Agents.AskForChanges(run, comment.Text));
            else if (review is { Uncommitted: > 0 } found)
            {
                message.Text = found.Message;
                Go(Step.Committing);
            }
            else if (review is not null) Accept(null);
        };
        dialog.SecondaryButtonClick += (sender, e) =>
        {
            e.Cancel = true;
            if (step == Step.Committing) Accept(null);
            else Go(Step.Asking);
        };
        dialog.CloseButtonClick += (sender, e) =>
        {
            if (step == Step.Looking) return;
            // Back, not away: what was typed stays.
            e.Cancel = true;
            if (doing is null) Go(Step.Looking);
        };
        dialog.Opened += (_, _) => _ = Watch();
        dialog.Closed += (_, _) => isClosed = true;
        message.TextChanged += (_, _) => Buttons();
        comment.TextChanged += (_, _) => Buttons();
        Go(Step.Looking);
    }

    public static ContentDialog Build(MainWindow shell, AgentRun run) => new AgentReviewDialog(shell, run).dialog;

    private void Say(string? text) => problem.Content = text is null ? null : AgentParts.Problem(text);

    // Decisions

    private void Go(Step to)
    {
        step = to;
        if (to == Step.Asking) Prefill();
        bottom.Content = null;
        bottom.Content = to switch
        {
            Step.Committing => Ui.Column(8, Ui.Text(
                $"{(review?.Uncommitted == 1 ? "1 file has" : $"{review?.Uncommitted} files have")} changes that aren’t committed. Commit them on the branch with this message, or accept and leave them as they are.",
                14, wrap: true), message),
            Step.Asking => Ui.Column(8, Ui.Text(
                "The agent goes on with the same session in a new terminal and reads this first. It is kept in the item’s notes too. A terminal it still has open closes.",
                14, wrap: true), comment),
            _ => Discard(),
        };
        Buttons();
        var box = to == Step.Committing ? message : to == Step.Asking ? comment : null;
        if (box is null) return;
        void Take(object sender, RoutedEventArgs e)
        {
            box.Loaded -= Take;
            if (!isClosed) box.Focus(FocusState.Programmatic);
        }
        box.Loaded += Take;
    }

    private void Prefill()
    {
        if (comment.Text != prefilled) return;
        comment.Text = review?.ChangesAsComment ?? "";
        // The box turns line breaks into its own.
        prefilled = comment.Text;
        comment.SelectionStart = comment.Text.Length;
    }

    private void Buttons()
    {
        var isFree = review is not null && doing is null;
        (dialog.PrimaryButtonText, dialog.SecondaryButtonText, dialog.CloseButtonText) = step switch
        {
            Step.Committing => ("Commit and Accept", "Accept Without", "Back"),
            Step.Asking => ("Send", "", "Back"),
            _ => ("Accept", "Ask for Changes…", "Close"),
        };
        dialog.DefaultButton = ContentDialogButton.Primary;
        dialog.IsPrimaryButtonEnabled = isFree && step switch
        {
            Step.Committing => !string.IsNullOrWhiteSpace(message.Text),
            Step.Asking => !string.IsNullOrWhiteSpace(comment.Text),
            _ => true,
        };
        dialog.IsSecondaryButtonEnabled = isFree;
        message.IsEnabled = comment.IsEnabled = doing is null;
        if (step == Step.Looking && bottom.Content is Grid row && row.Children[0] is Button discard) discard.IsEnabled = isFree;
    }

    private Grid Discard()
    {
        var button = new Button { Content = "Discard…", MinHeight = 32 }.Tip("Remove the branch’s folder with what isn’t committed").Id("review-discard");
        // A dialog can't open over a dialog, so this asks beside the button.
        var ask = new Flyout();
        ask.Opening += (_, _) => ask.Content = Ui.Column(12,
            Ui.BodyStrong("Discard this work?"),
            Ui.Text(review?.DiscardMessage ?? "", 13, wrap: true).Width(320),
            new Button { Content = "Discard", Style = Dialogs.DangerButtonStyle() }.Id("review-discard-confirm").Clicked(() =>
            {
                ask.Hide();
                _ = Decide("Removing the folder…", () => model.Agents.Discard(run));
            }));
        button.Flyout = ask;
        return Ui.Columns("auto,*", button, doing is null ? null : GitHubParts.Waiting(doing).Margin(12, 0, 0, 0));
    }

    private void Accept(string? words) => _ = Decide(words is null ? "Moving it to Done…" : "Committing…", () => model.Agents.Accept(run, words));

    /// Runs a decision. The dialog closes when it worked.
    private async Task Decide(string text, Func<Task> work)
    {
        if (doing is not null) return;
        doing = text;
        Buttons();
        problem.Content = GitHubParts.Waiting(text);
        string? failure = null;
        try { await work(); }
        catch (CoreException error) { failure = error.UserMessage; }
        doing = null;
        if (failure is null)
        {
            if (!isClosed) dialog.Hide();
        }
        else if (isClosed) model.ErrorMessage = failure;
        else
        {
            Say(failure);
            Buttons();
            // Left on Close, the focus would take the highlight from the main button.
            var first = step == Step.Committing ? message : step == Step.Asking ? comment : (bottom.Content as Grid)?.Children[0] as Control;
            first?.Focus(FocusState.Programmatic);
            // It may be refused because the task changed a moment ago: then this shows how.
            try
            {
                var found = await model.Agents.Review(run);
                if (!isClosed) Show(found);
            }
            catch (CoreException) { }
        }
        model.Reload();
    }

    // Reading

    /// Reads the review, and its checks again while they run.
    private async Task Watch()
    {
        while (!isClosed)
        {
            try
            {
                var found = await model.Agents.Review(run);
                if (isClosed) return;
                Show(found);
            }
            catch (CoreException error)
            {
                // After a decision there is nothing to review; what is shown stays until it closes.
                if (isClosed || review is not null || doing is not null) return;
                body.Content = null;
                Say(error.UserMessage);
                return;
            }
            do await Task.Delay(1000);
            while (!isClosed && !(isChecking || review is { ChecksRun: true } || ChecksAreDue));
        }
    }

    /// The app starts them by itself; held ones wait for the person instead.
    private bool ChecksAreDue => model.Agents.Runs.Any(one => one.Id == run.Id && one.Checks is AgentCheckSummary.Due or AgentCheckSummary.Running);

    private void Show(AgentReview found)
    {
        var before = review;
        review = found;
        // The core counts them as seen from now on, so they have to be drawn.
        if (before is null || !Json.Same(before.TaskChanges, found.TaskChanges)) ShowChanges(found);
        if (before is null || !Json.Same(before.Checks, found.Checks)) ShowChecks();
        if (before is null || !Json.Same(before.Files, found.Files)) ShowFiles(found);
        if (before is null) Buttons();
    }

    /// What others wrote in the task while the agent worked, which it doesn't know.
    private void ShowChanges(AgentReview found)
    {
        if (step == Step.Asking) Prefill();
        changes.Content = null;
        if (found.TaskChanges.Count == 0) return;
        var list = Ui.Column(2);
        foreach (var line in found.TaskChanges)
        {
            var isGone = line.Kind == AgentDiffKind.Removed;
            var mark = Ui.Text(isGone ? "−" : "+", 13, FontWeights.SemiBold, isGone ? Ui.Critical : Ui.Success).Tip(isGone ? "Not any more" : "New");
            mark.VerticalAlignment = VerticalAlignment.Top;
            list.Children.Add(Ui.Columns("20,*", mark, Ui.Text(line.Text, 13, wrap: true)));
        }
        changes.Content = Ui.Card(Ui.Column(6,
            Ui.Row(8, Ui.Icon("\uE7BA", 14, Ui.Caution), Ui.BodyStrong("The task changed while the agent worked").Id("review-task-changes")),
            new ScrollViewer { Content = list, MaxHeight = 96 },
            Ui.Text("It worked from the text before this. Accept the work as it is, or tell the agent with Ask for Changes.", 12, null, Ui.TextSecondary, wrap: true)), 12);
    }

    private void ShowChecks()
    {
        if (review is not { } found) return;
        if (found.Checks.Count == 0)
        {
            checks.Content = Ui.Text("This project has no checks. Add some, such as cargo test, in Project Settings.", 13, null, Ui.TextSecondary, wrap: true);
            return;
        }
        var isRunning = isChecking || found.ChecksRun;
        var list = Ui.Column(4);
        for (var index = 0; index < found.Checks.Count; index++) list.Children.Add(Check(found.Checks[index], index));
        var again = Ui.Button(isRunning ? "Running Checks…" : found.ChecksWait ? "Run Checks" : "Run Checks Again", () => _ = RunChecks()).Id("review-run-checks");
        again.IsEnabled = !isRunning;
        checks.Content = Ui.Column(6,
            found.ChangedChecks.Count == 0 ? null
                : AgentParts.Problem($"The agent changed files the checks are made of: {string.Join(", ", found.ChangedChecks)}"),
            new ScrollViewer { Content = list, MaxHeight = 150 }, again);
    }

    private FrameworkElement Check(AgentCheck check, int index)
    {
        var command = Ui.Text(check.Command, 12).Tip(check.Command).Margin(8, 0, 10, 0);
        command.FontFamily = Ui.Mono;
        var label = Ui.Columns("auto,auto,auto", AgentParts.Icon(check.State), command, Ui.Text(check.Status, 12, null, Ui.TextSecondary).Id($"review-check-{index}"));
        if (check.Output.Length == 0) return label;
        var output = Ui.Text(check.Output, 12, wrap: true);
        output.FontFamily = Ui.Mono;
        output.IsTextSelectionEnabled = true;
        var expander = new Expander
        {
            Header = label, Content = output, IsExpanded = openChecks.Contains(index),
            HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
        }.Id($"review-check-output-{index}", check.Command);
        expander.Expanding += (_, _) => openChecks.Add(index);
        expander.Collapsed += (_, _) => openChecks.Remove(index);
        return expander;
    }

    private async Task RunChecks()
    {
        isChecking = true;
        Say(null);
        ShowChecks();
        string? failure = null;
        try
        {
            await model.Agents.RunChecks(run, byHand: true);
            // Asked for once the dialog is gone, changes of the task would count as seen.
            if (!isClosed)
            {
                var found = await model.Agents.Review(run);
                if (!isClosed) Show(found);
            }
        }
        catch (CoreException error) { failure = error.UserMessage; }
        isChecking = false;
        model.Agents.ReloadRuns();
        if (isClosed) return;
        if (failure is not null) Say(failure);
        ShowChecks();
    }

    private void ShowFiles(AgentReview found)
    {
        if (found.Files.Count == 0)
        {
            path = null;
            body.Content = Ui.Unavailable("\uE8A5", "No Files Changed", "The agent left the branch’s folder as it was.");
            return;
        }
        var list = new ListView { SelectionMode = ListViewSelectionMode.Single }.Id("review-files", "Changed files");
        foreach (var file in found.Files)
        {
            var name = Ui.Text(file.Path, 12).Tip(file.Path);
            var item = new ListViewItem
            {
                Content = Ui.Columns("*,auto", name, Ui.Row(6,
                    file.Change == AgentFileChange.Changed ? null : Ui.Text(file.Change == AgentFileChange.Added ? "New" : "Deleted", 12, null, Ui.TextSecondary),
                    file.Added > 0 ? Ui.Text($"+{file.Added}", 12, null, Ui.Success) : null,
                    file.Removed > 0 ? Ui.Text($"−{file.Removed}", 12, null, Ui.Critical) : null).Margin(8, 0, 0, 0)),
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Tag = file.Path,
            }.Id($"review-file-{file.Path}", file.Path);
            list.Items.Add(item);
            if (file.Path == path) list.SelectedItem = item;
        }
        list.SelectionChanged += (_, _) =>
        {
            if (list.SelectedItem is ListViewItem { Tag: string picked } && picked != path) _ = Read(picked);
        };
        Border Frame(UIElement inside) => new()
        {
            Child = inside, BorderBrush = Ui.CardStroke, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(4), Background = Ui.CardBackgroundSecondary,
        };
        // Taken out of the old drawing first: an element has one parent.
        if (lines.Parent is Border old) old.Child = null;
        body.Content = Ui.Columns("2*,10,5*", Frame(list), null, Frame(lines));
        if (list.SelectedItem is null) list.SelectedIndex = 0;
        else if (path is not null) _ = Read(path);
    }

    private async Task Read(string file)
    {
        path = file;
        var round = ++linesAsked;
        var skipped = review?.Files.FirstOrDefault(one => one.Path == file)?.Skipped ?? "";
        if (skipped.Length > 0)
        {
            Note($"{skipped}. Open the folder to look at it.");
            return;
        }
        List<AgentDiffLine>? found = null;
        string? failure = null;
        try { found = await model.Agents.Lines(run, file); }
        catch (CoreException error) { failure = error.UserMessage; }
        if (isClosed || round != linesAsked) return;
        if (found is null) Note(failure ?? "");
        else if (found.Count == 0) Note("Only its permissions changed, or it is empty.");
        else lines.Content = new ScrollViewer
        {
            // Only the lines in view are made: a file can have more than a thousand.
            Content = new ItemsRepeater { ItemsSource = found, ItemTemplate = new DiffLines(), Layout = new StackLayout() }.Margin(0, 6, 0, 6),
        }.Id("review-lines", $"Changes in {file}");
    }

    private void Note(string text) => lines.Content = Ui.Text(text, 13, null, Ui.TextSecondary, wrap: true).Margin(12).Id("review-lines-note");
}

/// One changed line of a file: its number, + or −, and its text.
internal sealed partial class DiffLines : IElementFactory
{
    public UIElement GetElement(ElementFactoryGetArgs args)
    {
        var line = (AgentDiffLine)args.Data;
        TextBlock Mono(string text, Microsoft.UI.Xaml.Media.Brush? brush = null, bool wrap = false)
        {
            var block = Ui.Text(text, 12, null, brush, wrap);
            block.FontFamily = Ui.Mono;
            block.VerticalAlignment = VerticalAlignment.Top;
            return block;
        }
        var number = Mono(line.Kind == AgentDiffKind.Gap ? "⋯" : $"{line.Number}", Ui.TextSecondary);
        number.TextAlignment = TextAlignment.Right;
        var row = Ui.Columns("44,24,*", number,
            Mono(line.Kind switch { AgentDiffKind.Added => "+", AgentDiffKind.Removed => "−", _ => "" }).Margin(9, 0, 0, 0),
            Mono(line.Text, wrap: true).Margin(0, 0, 8, 0));
        row.Padding = new Thickness(0, 1, 0, 1);
        if (line.Kind == AgentDiffKind.Added) row.Background = Ui.Solid(Ui.Token("green", 0.18));
        if (line.Kind == AgentDiffKind.Removed) row.Background = Ui.Solid(Ui.Token("red", 0.16));
        return row;
    }

    public void RecycleElement(ElementFactoryRecycleArgs args) { }
}
