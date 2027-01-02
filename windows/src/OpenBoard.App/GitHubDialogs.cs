using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using OpenBoard.Core;

namespace OpenBoard.App;

/// A project's way to GitHub: connect, choose a repository, and pick the issues to import. It opens at
/// the first of these that isn't done.
internal sealed class GitHubDialog
{
    private enum Stage { SignIn, Repository, Issues }

    private readonly AppModel model;
    /// Nothing until a repository is chosen, when the dialog is to make a project of it.
    private string? projectId;
    private readonly GitHubModel hub;
    private readonly ContentDialog dialog;
    private readonly ContentControl problemHost = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
    private readonly ContentControl body = new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch, IsTabStop = false,
    };
    private readonly ContentControl workingHost = new() { IsTabStop = false };
    private Stage? stage;
    private object? drawn;
    private string? picked;
    private IssueChoice choice = new();
    private string? working;
    private bool isClosed;
    /// Every open issue, and new ones by themselves, instead of some chosen by hand.
    private bool addsAll;

    private GitHubDialog(AppModel model, Project? project)
    {
        this.model = model;
        projectId = project?.Id;
        hub = model.GitHub;
        addsAll = model.IsAddingAllIssues;
        dialog = new ContentDialog { CloseButtonText = "Cancel" }.Id("github-dialog");
        dialog.Resources["ContentDialogMaxWidth"] = 640.0;
        dialog.Resources["ContentDialogMaxHeight"] = 760.0;
        // A click on the window behind it, on the way back from the browser, would stop the waiting.
        dialog.Tag = (Func<bool>)(() => hub.SignIn is null && working is null);
        var content = Ui.Column(12, problemHost, body, workingHost);
        content.Width = 520;
        dialog.Content = content;
        dialog.PrimaryButtonClick += (sender, e) =>
        {
            // The dialog stays until the work went well.
            e.Cancel = true;
            if (stage == Stage.Repository) _ = Link();
            else if (stage == Stage.Issues) _ = addsAll ? AddAll() : Import();
        };
        dialog.Opened += (_, _) =>
        {
            hub.Changed += Update;
            Update();
            _ = hub.LoadAccount();
        };
        dialog.Closed += (_, _) =>
        {
            isClosed = true;
            hub.Changed -= Update;
            hub.CancelSignIn();
        };
        Update();
    }

    public static ContentDialog Build(AppModel model, Project? project) => new GitHubDialog(model, project).dialog;

    private GitHubLink? Linked => model.GitHubLinkOf(projectId);

    private Task LoadPreview() => projectId is { } id ? hub.LoadPreview(id) : Task.CompletedTask;

    private void Update()
    {
        if (isClosed) return;
        var now = hub.SignIn is not null || !hub.IsSignedIn ? Stage.SignIn : Linked is null ? Stage.Repository : Stage.Issues;
        if (now != stage)
        {
            stage = now;
            drawn = null;
            ShowProblem(null);
            dialog.Title = now switch
            {
                Stage.SignIn => "Connect GitHub",
                Stage.Repository => "Choose a Repository",
                _ => $"Import Issues of {Linked!.Repository}",
            };
            dialog.CloseButtonText = now == Stage.SignIn ? "Close" : "Cancel";
            choice = new IssueChoice();
            picked = null;
            // These say so through `Changed`, which comes back here.
            if (now == Stage.Repository) _ = hub.LoadRepositories();
            if (now == Stage.Issues) _ = LoadPreview();
        }
        object shows = stage switch
        {
            Stage.SignIn => (hub.Account, hub.SignIn is null),
            Stage.Repository => hub.Repositories,
            _ => hub.Preview,
        };
        if (!shows.Equals(drawn))
        {
            drawn = shows;
            body.Content = stage switch
            {
                Stage.SignIn => SignIn(),
                Stage.Repository => Repositories(),
                _ => Issues(),
            };
            TakeFocus();
        }
        Buttons();
    }

    /// Each step starts in its first control. Left on Cancel, the focus would also take the highlight
    /// from the main button.
    private void TakeFocus()
    {
        if (body.Content is not FrameworkElement shown) return;
        void Take(object sender, RoutedEventArgs e)
        {
            shown.Loaded -= Take;
            if (!isClosed && FocusManager.FindFirstFocusableElement(shown) is Control first) first.Focus(FocusState.Programmatic);
        }
        shown.Loaded += Take;
    }

    private void Buttons()
    {
        var count = stage == Stage.Issues && hub.Preview.Value is { } preview ? choice.Chosen(preview.Issues).Count : 0;
        dialog.PrimaryButtonText = stage switch
        {
            Stage.Repository when hub.Repositories.Value is { Count: > 0 } => projectId is null ? "Add Project" : "Link Repository",
            Stage.Issues when addsAll && hub.Preview.Value is { } all => all.Issues.Count == 0 ? "Add New Issues" : $"Add All {IssueChoice.Count(all.Issues.Count)}",
            Stage.Issues when hub.Preview.Value is { Issues.Count: > 0 } => $"Import {IssueChoice.Count(count)}",
            _ => "",
        };
        dialog.DefaultButton = dialog.PrimaryButtonText.Length > 0 ? ContentDialogButton.Primary : ContentDialogButton.None;
        dialog.IsPrimaryButtonEnabled = working is null && (stage == Stage.Repository ? picked is not null : addsAll || count > 0);
        body.IsEnabled = working is null;
        workingHost.Content = working is null ? null : GitHubParts.Waiting(working);
    }

    private void ShowProblem(GitHubProblem? problem) =>
        problemHost.Content = problem is null ? null : GitHubParts.Problem(hub, problem);

    private FrameworkElement SignIn()
    {
        if (hub.SignIn is not null) return new GitHubSignInView(hub);
        if (!hub.Account.IsDone) return GitHubParts.Waiting("Checking…");
        return hub.Account.Problem is { } problem
            ? Failure("Couldn’t Check the Sign-In", problem, hub.LoadAccount) : new GitHubSignInView(hub);
    }

    private FrameworkElement Failure(string title, GitHubProblem problem, Func<Task> again)
    {
        var actions = new List<UIElement>();
        if (problem.NeedsAccess) actions.Add(GitHubParts.AccessButton(hub));
        actions.Add(problem.NeedsSignIn ? Ui.Button("Connect Again…", () => _ = hub.Connect()).Id("github-connect")
            : Ui.Button("Try Again", () => _ = again()).Id("github-again"));
        return Ui.Unavailable("\uE7BA", title, problem.Message, actions.ToArray()).Margin(0, 24, 0, 24);
    }

    private FrameworkElement Repositories()
    {
        if (!hub.Repositories.IsDone) return GitHubParts.Waiting("Loading your repositories…");
        if (hub.Repositories.Problem is { } problem) return Failure("Couldn’t Load Your Repositories", problem, hub.LoadRepositories);
        var all = hub.Repositories.Value ?? new List<GitHubRepository>();
        if (all.Count == 0)
            return Ui.Unavailable("\uE8B7", "No Repositories Yet",
                "On GitHub, choose which repositories Mugen may use. It sees only the ones you pick. Then check again.",
                GitHubParts.AccessButton(hub), Ui.Button("Check Again", () => _ = hub.LoadRepositories()).Id("github-again")).Margin(0, 24, 0, 24);
        var search = new TextBox { PlaceholderText = "Search repositories" }.Id("github-repository-search", "Search repositories");
        var none = Ui.Caption("No repository has that name.");
        var list = new ListView { SelectionMode = ListViewSelectionMode.Single, Height = 320 }.Id("github-repositories", "Repositories");
        void Fill()
        {
            var words = search.Text.Trim();
            var found = all.Where(one => one.Name.Contains(words, StringComparison.CurrentCultureIgnoreCase)).ToList();
            list.Items.Clear();
            foreach (var one in found)
            {
                var item = new ListViewItem
                {
                    Content = Ui.Columns("*,auto", Ui.Text(one.Name),
                        one.IsPrivate ? Ui.Row(6, Ui.Icon("\uE72E", 11, Ui.TextSecondary), Ui.Text("Private", 12, null, Ui.TextSecondary)) : null),
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Tag = one.Name,
                }.Id($"github-repository-{one.Name}", one.Name);
                list.Items.Add(item);
                if (one.Name == picked) list.SelectedItem = item;
            }
            // A search that hides the picked repository unpicks it: Link always acts on a row in view.
            if (list.SelectedItem is null) picked = null;
            none.Visibility = found.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
            Buttons();
        }
        list.SelectionChanged += (_, _) =>
        {
            if (list.SelectedItem is not ListViewItem { Tag: string name }) return;
            picked = name;
            Buttons();
        };
        search.TextChanged += (_, _) => Fill();
        Fill();
        list.Height = 240;
        return Ui.Column(10, search, none, list, GitHubParts.Missing(hub));
    }

    private FrameworkElement Issues()
    {
        if (!hub.Preview.IsDone) return GitHubParts.Waiting("Loading the open issues…");
        if (hub.Preview.Problem is { } problem) return Failure("Couldn’t Load the Issues", problem, LoadPreview);
        if (hub.Preview.Value is not { } preview) return new Grid();
        var adds = Linked is { AddsNew: true };
        if (adds) addsAll = false;
        var some = SomeIssues(preview);
        if (adds) return some;
        var all = new CheckBox { Content = "Add every open issue, and new ones as they’re opened", IsChecked = addsAll }.Id("github-adds-new");
        var about = Ui.Text("Moving a work item to Done closes its issue for everyone. Deleting one here leaves the issue, and it doesn’t come back.",
            12, null, Ui.TextSecondary, wrap: true);
        void Show()
        {
            addsAll = all.IsChecked == true;
            some.Visibility = addsAll ? Visibility.Collapsed : Visibility.Visible;
            Buttons();
        }
        all.Checked += (_, _) => Show();
        all.Unchecked += (_, _) => Show();
        some.Visibility = addsAll ? Visibility.Collapsed : Visibility.Visible;
        return Ui.Column(10, all, about, some);
    }

    private FrameworkElement SomeIssues(GitHubPreview preview)
    {
        if (preview.Issues.Count == 0)
            return Ui.Unavailable("\uE73E", "Nothing to Import", preview.AlreadyLinked > 0
                ? $"Every open issue of {preview.Repository} is on a board already." : $"{preview.Repository} has no open issues.").Margin(0, 24, 0, 24);
        var list = new ListView { SelectionMode = ListViewSelectionMode.None, Height = 340 }.Id("github-issues", "Open issues");
        Button all = null!;
        bool AllTicked() => choice.Chosen(preview.Issues).Count == choice.Shown(preview.Issues).Count;
        void Count()
        {
            all.Content = AllTicked() ? "Untick All" : "Tick All";
            Buttons();
        }
        void Fill()
        {
            list.Items.Clear();
            foreach (var issue in choice.Shown(preview.Issues))
            {
                var box = new CheckBox
                {
                    IsChecked = !choice.Skipped.Contains(issue.Number),
                    HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch,
                    Content = Ui.Columns("44,*,auto", Ui.Caption($"#{issue.Number}"), Ui.Text(issue.Title).Tip(issue.Title),
                        LabelNames(issue)),
                }.Id($"github-issue-{issue.Number}", $"#{issue.Number} {issue.Title}");
                void Ticked(object sender, RoutedEventArgs e)
                {
                    choice.Tick(issue.Number, box.IsChecked == true);
                    Count();
                }
                box.Checked += Ticked;
                box.Unchecked += Ticked;
                list.Items.Add(new ListViewItem { Content = box, HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false });
            }
            Count();
        }
        all = Ui.Button("", () =>
        {
            choice.TickAll(preview.Issues, !AllTicked());
            Fill();
        }).Id("github-tick-all", "Tick or untick all");
        var labels = new ComboBox { MinWidth = 160 }.Id("github-label", "Show only issues with this label");
        labels.Items.Add(new ComboBoxItem { Content = "Every label" });
        foreach (var label in IssueChoice.Labels(preview.Issues)) labels.Items.Add(new ComboBoxItem { Content = label, Tag = label });
        labels.SelectedIndex = 0;
        labels.SelectionChanged += (_, _) =>
        {
            choice.Label = (labels.SelectedItem as ComboBoxItem)?.Tag as string;
            Fill();
        };
        Fill();
        return Ui.Column(10, Ui.Columns("*,auto", all, labels.Items.Count > 1 ? labels : null), list,
            preview.AlreadyLinked == 0 ? null : Ui.Caption($"Not listed because they are on a board already: {preview.AlreadyLinked}"));
    }

    private static TextBlock LabelNames(GitHubIssue issue)
    {
        var people = issue.People.Count == 0 ? "" : GitHubTask.NamesOf(issue.People);
        var names = Ui.Text(string.Join(" · ", new[] { people, string.Join(", ", issue.Labels) }.Where(text => text.Length > 0)), 12, null, Ui.TextSecondary).Margin(10, 0, 0, 0);
        names.MaxWidth = 140;
        return names;
    }

    private Task Link()
    {
        if (picked is not { } repository) return Task.CompletedTask;
        if (projectId is { } known) return Run($"Linking {repository}…", () => hub.Link(known, repository), Follow);
        var made = "";
        return Run($"Adding {repository}…", async () => made = await hub.AddProject(repository), () =>
        {
            projectId = made;
            Follow();
            // Whoever stops here finds the new board open.
            model.Destination = Destination.Project(made);
            model.ProjectTab = ProjectTab.WorkItems;
        });

        void Follow()
        {
            // Everything is the usual choice for a repository that was just linked; the next step says how many.
            addsAll = true;
            model.Reload();
        }
    }

    /// Turns the switch on, then syncs once, which brings the issues in.
    private Task AddAll() => projectId is not { } id ? Task.CompletedTask : Run("Adding the open issues…", async () =>
    {
        hub.SetAddsNew(id, true);
        await hub.Sync(id);
    }, ShowBoard);

    private Task Import()
    {
        if (projectId is not { } id || hub.Preview.Value is not { } preview) return Task.CompletedTask;
        var numbers = choice.Chosen(preview.Issues).Select(issue => issue.Number).ToList();
        return Run($"Importing {IssueChoice.Count(numbers.Count)}…", () => hub.Import(id, numbers), ShowBoard);
    }

    private void ShowBoard()
    {
        if (projectId is { } id) model.Destination = Destination.Project(id);
        model.ProjectTab = ProjectTab.WorkItems;
        model.Reload();
        if (!isClosed) dialog.Hide();
    }

    private async Task Run(string text, Func<Task> work, Action done)
    {
        if (working is not null) return;
        working = text;
        ShowProblem(null);
        Buttons();
        GitHubProblem? problem = null;
        try { await work(); }
        catch (CoreException error) { problem = hub.Explain(error); }
        working = null;
        if (problem is null) done();
        // Closed meanwhile: a failure still has to be seen.
        else if (isClosed) model.ErrorMessage = problem.Message;
        else ShowProblem(problem);
        Update();
    }
}

internal static class GitHubPrompts
{
    /// Asks for the branch's name, then makes it in a folder of its own.
    public static ContentDialog StartWork(AppModel model, TaskItem task)
    {
        var hub = model.GitHub;
        var branch = new TextBox { Header = Ui.FieldName("Branch"), FontFamily = Ui.Mono }.Id("start-work-branch", "Branch");
        var offline = new CheckBox { Content = "Start from what is already here, without fetching" }
            .Tip("For when you’re offline. The branch may miss the newest commits.").Id("start-work-offline");
        var status = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        try { branch.Text = hub.SuggestedBranch(task.Id); }
        catch (CoreException error) { status.Content = GitHubParts.Problem(hub, hub.Explain(error)); }
        var isWorking = false;
        var isClosed = false;
        var dialog = new ContentDialog
        {
            Title = $"Start Work on {model.Identifier(task)}",
            PrimaryButtonText = "Start Work",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
            Tag = (Func<bool>)(() => !isWorking),
        }.Id("start-work");
        var content = Ui.Column(14,
            Ui.Text("Makes a branch in a folder of its own, beside the project’s folder, and moves the work item to In Progress. What you have open now stays as it is.",
                14, null, Ui.TextSecondary, wrap: true),
            branch, offline, status);
        content.Width = 460;
        dialog.Content = content;
        void Ready()
        {
            dialog.IsPrimaryButtonEnabled = !isWorking && !string.IsNullOrWhiteSpace(branch.Text);
            branch.IsEnabled = offline.IsEnabled = !isWorking;
        }
        branch.TextChanged += (_, _) => Ready();
        Ready();
        dialog.Closed += (_, _) => isClosed = true;
        dialog.PrimaryButtonClick += (sender, e) =>
        {
            e.Cancel = true;
            _ = Start();
        };
        return dialog;

        async Task Start()
        {
            if (isWorking) return;
            isWorking = true;
            Ready();
            status.Content = GitHubParts.Waiting(offline.IsChecked == true ? "Making the branch…" : "Getting the newest commits…");
            GitHubProblem? problem = null;
            try { await hub.StartWork(task.Id, branch.Text.Trim(), offline.IsChecked == true); }
            catch (CoreException error) { problem = hub.Explain(error); }
            isWorking = false;
            if (problem is null)
            {
                model.Reload();
                if (!isClosed) dialog.Hide();
            }
            else if (isClosed) model.ErrorMessage = problem.Message;
            else
            {
                status.Content = GitHubParts.Problem(hub, problem);
                Ready();
            }
        }
    }

    public static ContentDialog CreateIssue(AppModel model, TaskItem task)
    {
        var dialog = Dialogs.Confirmation("Create an issue on GitHub?",
            $"Its title, notes, and labels go to {model.GitHubLinkOf(task.ProjectId)?.Repository ?? "GitHub"}, and both sides stay the same from then on.",
            "Create Issue", destructive: false);
        dialog.PrimaryButtonClick += (_, _) => _ = model.CreateGitHubIssue(task);
        return dialog;
    }

    public static ContentDialog Join(AppModel model, AppModel.JoinQuestion question)
    {
        var dialog = Dialogs.Confirmation(question.Title, "On GitHub you’ll be assigned to it together.", "Join", destructive: false).Id("join-issue");
        dialog.PrimaryButtonClick += (_, _) => model.Take(question.Task, join: true);
        return dialog;
    }

    public static ContentDialog SendWords(AppModel model, TaskItem task)
    {
        var dialog = Dialogs.Confirmation("Replace the issue’s title and description?",
            "Everyone who can see the issue will see them.", "Send", destructive: false).Id("send-words");
        dialog.PrimaryButtonClick += (_, _) => _ = model.SendWords(task);
        return dialog;
    }

    public static ContentDialog Notice(string message) => new ContentDialog
    {
        Title = "GitHub",
        Content = Ui.Text(message, 14, wrap: true).Id("github-notice-text"),
        CloseButtonText = "OK",
        DefaultButton = ContentDialogButton.Close,
    }.Id("github-notice");
}
