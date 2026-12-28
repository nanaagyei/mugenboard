using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

internal static class AgentDialogs
{
    /// Shows the brief, the agent, and the branch, and starts the agent in a terminal. The brief is sent
    /// as it is shown here.
    public static ContentDialog Start(AppModel model, TaskItem task)
    {
        var agents = model.Agents;
        var choice = (Agent: "", Branch: "");
        // The choice the brief below was written for, and the brief.
        ((string Agent, string Branch) Choice, string Brief)? written = null;
        var isWorking = false;
        var isClosed = false;
        var asked = 0;
        // Set once every control is there.
        Action<(string, string)> choose = _ => { };
        var status = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        agents.Reload();
        try { choice = (agents.Suggested(task.ProjectId) ?? agents.Profiles.FirstOrDefault()?.Id ?? "", model.GitHub.SuggestedBranch(task.Id)); }
        catch (CoreException error) { status.Content = AgentParts.Problem(error.UserMessage); }

        var agent = AgentParts.Picker(null, agents.Profiles, choice.Agent, id => choose((id ?? "", choice.Branch)), "start-agent-agent");
        agent.Header = "Agent";
        var branch = new TextBox { Header = Ui.FieldName("Branch"), FontFamily = Ui.Mono, Text = choice.Branch, IsSpellCheckEnabled = false }.Id("start-agent-branch", "Branch");
        branch.TextChanged += (_, _) => choose((choice.Agent, branch.Text.Trim()));
        var offline = new CheckBox { Content = "Start from what is already here, without fetching" }
            .Tip("For when you’re offline. The branch may miss the newest commits.").Id("start-agent-offline");
        var brief = Ui.Text("", 13, wrap: true).Id("start-agent-brief");
        brief.IsTextSelectionEnabled = true;
        brief.TextTrimming = TextTrimming.None;
        var shown = new Border
        {
            Child = new ScrollViewer { Content = brief, Padding = new Thickness(12, 10, 12, 10), Height = 240 },
            Background = Ui.CardBackgroundSecondary, BorderBrush = Ui.CardStroke, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(4),
        };
        branch.Margin = new Thickness(12, 0, 0, 0);
        var content = Ui.Column(12, Ui.Columns("auto,*", agent, branch), offline,
            Ui.BodyStrong("What the agent will read"), shown,
            Ui.Text("Read it before you start: other people may have written parts of the task. A terminal opens in the branch’s folder, and the agent asks before it acts the way it always does.",
                12, null, Ui.TextSecondary, wrap: true),
            status);
        content.Width = 600;
        var dialog = new ContentDialog
        {
            Title = $"Start with Agent on {model.Identifier(task)}",
            Content = content,
            PrimaryButtonText = "Start",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            Tag = (Func<bool>)(() => !isWorking),
        }.Id("start-agent");
        dialog.Resources["ContentDialogMaxWidth"] = 720.0;
        dialog.Resources["ContentDialogMaxHeight"] = 800.0;
        dialog.Closed += (_, _) => isClosed = true;
        dialog.PrimaryButtonClick += (sender, e) =>
        {
            // The dialog stays until the terminal opened.
            e.Cancel = true;
            _ = Begin();
        };
        choose = Choose;
        Ready();
        _ = Write();
        return dialog;

        void Ready()
        {
            dialog.IsPrimaryButtonEnabled = !isWorking && written?.Choice == choice;
            agent.IsEnabled = branch.IsEnabled = offline.IsEnabled = !isWorking;
        }

        void Choose((string, string) now)
        {
            if (now == choice) return;
            choice = now;
            Ready();
            _ = Write();
        }

        // Writes the brief once typing pauses.
        async Task Write()
        {
            var round = ++asked;
            var wanted = choice;
            if (wanted.Agent.Length == 0) return;
            if (written is not null) await Task.Delay(250);
            if (round != asked || isClosed) return;
            string? text = null, problem = null;
            try { text = await agents.Brief(task.Id, wanted.Agent, wanted.Branch); }
            catch (CoreException error) { problem = error.UserMessage; }
            if (round != asked || isClosed) return;
            written = text is null ? null : (wanted, text);
            if (text is not null) brief.Text = text;
            status.Content = problem is null ? null : AgentParts.Problem(problem);
            Ready();
        }

        async Task Begin()
        {
            if (isWorking || written is not { } sent || sent.Choice != choice) return;
            isWorking = true;
            Ready();
            var isOffline = offline.IsChecked == true;
            status.Content = GitHubParts.Waiting(isOffline ? "Making the branch…" : "Getting the newest commits…");
            string? problem = null;
            try { await agents.Start(new AgentStart(task.Id, sent.Choice.Agent, sent.Choice.Branch, isOffline, sent.Brief)); }
            catch (CoreException error) { problem = error.UserMessage; }
            isWorking = false;
            model.Reload();
            if (problem is null)
            {
                if (!isClosed) dialog.Hide();
            }
            else if (isClosed) model.ErrorMessage = problem;
            else
            {
                status.Content = AgentParts.Problem(problem);
                Ready();
                // Left on Cancel, the focus would take the highlight from Start.
                agent.Focus(FocusState.Programmatic);
            }
        }
    }

    public static ContentDialog Stop(AppModel model, AgentRun run)
    {
        var dialog = Dialogs.Confirmation($"Stop {model.Agents.Name(run.Agent) ?? "the agent"}?",
            "It ends with everything it started, and its item is handed back. What it did stays in the branch’s folder, and you can resume it.",
            "Stop", destructive: true);
        dialog.PrimaryButtonClick += (_, _) => model.StopAgent(run);
        return dialog;
    }

    /// A command of the person's own.
    public static ContentDialog Add(AgentsModel agents)
    {
        var draft = new AgentDraft();
        var problem = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        var dialog = new ContentDialog
        {
            Title = "Add Command", PrimaryButtonText = "Add", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = false,
        }.Id("add-agent");
        TextBox Box(string header, string hint, string id, string text, Action<string> typed, bool lines)
        {
            var box = new TextBox
            {
                Header = Ui.FieldName(header), PlaceholderText = hint, AcceptsReturn = lines, IsSpellCheckEnabled = false,
                MaxHeight = lines ? 120 : double.PositiveInfinity,
            }.Id(id, header);
            box.Text = text;
            if (lines) box.FontFamily = Ui.Mono;
            box.TextChanged += (_, _) =>
            {
                typed(box.Text);
                dialog.IsPrimaryButtonEnabled = draft.IsComplete;
            };
            return box;
        }
        var content = Ui.Column(12,
            Box("Name", "My Agent", "add-agent-name", "", text => draft.Name = text, false),
            Box("Program", "my-agent, or the full path to it", "add-agent-program", "", text => draft.Program = text, false),
            Ui.BodyStrong("Arguments").Margin(0, 6, 0, 0),
            Ui.Text("One argument per line. {brief} is where the brief goes, and {session} the session to resume. Leave empty what it can’t do.",
                12, null, Ui.TextSecondary, wrap: true),
            Box("Start with a brief", "None", "add-agent-open", draft.Open, text => draft.Open = text, true),
            Box("Work without a window", "None", "add-agent-headless", "", text => draft.Headless = text, true),
            Box("Resume a session", "None", "add-agent-resume", "", text => draft.Resume = text, true),
            Box("Print the version", "None", "add-agent-version", "", text => draft.Version = text, true));
        content.Width = 460;
        // What is wrong stays below the fields, in view however far they are scrolled.
        dialog.Content = Ui.Column(12, new ScrollViewer { Content = content, MaxHeight = 500, Padding = new Thickness(0, 0, 14, 0) }, problem);
        dialog.PrimaryButtonClick += (_, e) =>
        {
            try { agents.Add(draft); }
            catch (CoreException error)
            {
                e.Cancel = true;
                problem.Content = AgentParts.Problem(error.UserMessage);
            }
        };
        return dialog;
    }
}
