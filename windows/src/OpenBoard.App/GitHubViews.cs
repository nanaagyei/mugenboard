using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace OpenBoard.App;

/// Small parts the GitHub screens share.
internal static class GitHubParts
{
    public const string Glyph = "\uE943";
    private const string PullGlyph = "\uF003";

    public static void OpenPage(string address)
    {
        if (Uri.TryCreate(address, UriKind.Absolute, out var url) && url.Scheme is "https" or "http") _ = Launcher.LaunchUriAsync(url);
    }

    public static void Copy(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
    }

    public static StackPanel Waiting(string text) => Ui.Row(10,
        new ProgressRing { Width = 16, Height = 16, IsActive = true }, Ui.Text(text, 14, null, Ui.TextSecondary));

    /// Opens the page on GitHub where a person chooses which repositories Mugen may use.
    public static Button AccessButton(GitHubModel hub, string title = "Choose Repositories on GitHub…") =>
        Ui.Button(title, () => OpenPage(hub.AccessUrl)).Tip("Choose on GitHub which repositories Mugen may use").Id("github-access");

    /// Why something failed, and the button that helps when Mugen may not use the repository.
    public static Grid Problem(GitHubModel hub, GitHubProblem problem) => Ui.Columns("auto,*,auto",
        Ui.Icon("\uE7BA", 16, Ui.Caution).Margin(0, 0, 10, 0),
        Ui.Text(problem.Message, 14, wrap: true).Id("github-problem"),
        problem.NeedsAccess ? AccessButton(hub, "Give Access…").Margin(12, 0, 0, 0) : null);

    private static (string Glyph, Microsoft.UI.Xaml.Media.Brush Brush) Look(GitHubPull? pull) => pull?.State switch
    {
        null => ("\uEA3A", Ui.TextSecondary),
        GitHubPullState.ChangesRequested => ("\uE7BA", Ui.Caution),
        GitHubPullState.Approved => ("\uE73E", Ui.Success),
        GitHubPullState.Merged => (PullGlyph, Ui.Solid(Ui.Token("purple"))),
        GitHubPullState.Closed => ("\uE711", Ui.TextSecondary),
        _ => (PullGlyph, Ui.TextSecondary),
    };

    public static FontIcon PullIcon(GitHubPull? pull, double size) => Ui.Icon(Look(pull).Glyph, size, Look(pull).Brush);

    /// `#24 · Approved` on a card or row, or nothing for an item without an issue or pull request.
    public static Border? Chip(GitHubTask? item) => item?.Chip is not { } text ? null
        : Parts.Chip(PullIcon(item.Pull, 11), text, tip: item.Pull is { Title.Length: > 0 } pull ? pull.Title : $"GitHub issue {item.Issue}")
            .Id("github-chip", $"GitHub {text}");

    /// `@kofi` on a card or row: who has the issue on GitHub.
    public static Border? People(AppModel model, TaskItem task) =>
        model.GitHubOf(task) is not { } item || item.PeopleChip(model.IsMine(task)) is not { } text ? null
            : Parts.Chip(Ui.Icon(PersonParts.Glyph, 11, Ui.TextSecondary), text, tip: $"On GitHub: {item.Names}").Id("github-people-chip", $"On GitHub: {item.Names}");

    /// What each sign-in reaches, since only one of them sees someone else's repository by itself.
    public static TextBlock WhatSignInsSee() => Ui.Text(
        "Working in someone else’s repository? gh’s sign-in sees every repository you can open. Mugen’s own sees those whose owner installed its GitHub app.",
        12, null, Ui.TextSecondary, wrap: true);

    /// What to do when a repository isn't in the list. gh's sign-in has nothing to add to it.
    public static FrameworkElement? Missing(GitHubModel hub)
    {
        if (hub.Account.Value is { UsesGh: true }) return null;
        Button copy = null!;
        copy = Ui.Button("Copy Link for the Owner", () =>
        {
            Copy(hub.AccessUrl);
            copy.Content = "Copied";
        }).Id("github-copy-access");
        return Ui.Column(8,
            Ui.Text("Is one missing? Choose it on GitHub if it’s yours. If it’s someone else’s, its owner has to install Mugen’s GitHub app, or you use gh’s sign-in, which sees all you can open.",
                12, null, Ui.TextSecondary, wrap: true),
            new FlowPanel { Spacing = 8 }.With(AccessButton(hub), copy,
                Ui.Button("Use gh’s Sign-In", () => _ = hub.ConnectWithGh()).Id("github-use-gh")));
    }

    private static FlowPanel With(this FlowPanel panel, params UIElement[] children)
    {
        foreach (var child in children) panel.Children.Add(child);
        return panel;
    }
}

/// Connecting GitHub, step by step. Settings and a project's GitHub dialog show the same one, and
/// each stops waiting for the code when it closes.
internal sealed partial class GitHubSignInView : UserControl
{
    private readonly GitHubModel hub;
    private GitHubSignIn? drawn;

    public GitHubSignInView(GitHubModel hub)
    {
        this.hub = hub;
        IsTabStop = false;
        Draw();
        Loaded += (_, _) =>
        {
            hub.Changed += Update;
            // What came between drawing and showing.
            Update();
        };
        Unloaded += (_, _) => hub.Changed -= Update;
    }

    private void Update()
    {
        if (!ReferenceEquals(drawn, hub.SignIn)) Draw();
    }

    private void Draw()
    {
        drawn = hub.SignIn;
        var useGh = Ui.Button("Use gh’s Sign-In", () => _ = hub.ConnectWithGh())
            .Tip("Use the GitHub command’s sign-in on this computer").Id("github-use-gh");
        Content = drawn switch
        {
            null => Ui.Column(14,
                Ui.Text("Import issues, keep them the same as your work items, and see each item’s pull request. Mugen sees only the repositories you choose.",
                    14, null, Ui.TextSecondary, wrap: true),
                GitHubParts.WhatSignInsSee(),
                Ui.Row(8, Ui.Button("Connect GitHub…", () => _ = hub.Connect(), accent: true).Id("github-connect"), useGh)),
            { Problem: { } problem } => Ui.Column(14, GitHubParts.Problem(hub, problem),
                Ui.Row(8, Ui.Button("Get a New Code", () => _ = hub.Connect()).Id("github-connect"), useGh)),
            { Code: { } code } => Enter(code),
            _ => GitHubParts.Waiting(drawn.Working),
        };
    }

    private StackPanel Enter(GitHubCode code)
    {
        var shown = new TextBlock
        {
            Text = code.Code, FontSize = 28, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, FontFamily = Ui.Mono, IsTextSelectionEnabled = true,
        }.Id("github-code", $"Code {code.Code}");
        Button copy = null!;
        copy = Ui.Button("Copy Code", () =>
        {
            GitHubParts.Copy(code.Code);
            copy.Content = "Copied";
        }).Id("github-copy-code");
        return Ui.Column(14,
            Ui.Text("Enter this code on GitHub to connect it to Mugen.", wrap: true),
            shown,
            Ui.Row(8, Ui.Button("Open GitHub", () => GitHubParts.OpenPage(code.Url), accent: true).Id("github-open"), copy,
                Ui.Button("Cancel", hub.CancelSignIn).Id("github-cancel")),
            GitHubParts.Waiting("Waiting for you to enter it…"));
    }
}

/// Settings › GitHub: the sign-in.
internal sealed partial class GitHubAccountView : UserControl
{
    private readonly GitHubModel hub;
    private (Asked<GitHubAccount>, bool) drawn;

    public GitHubAccountView(GitHubModel hub)
    {
        this.hub = hub;
        IsTabStop = false;
        Draw();
        Loaded += (_, _) =>
        {
            hub.Changed += Update;
            _ = hub.LoadAccount();
        };
        Unloaded += (_, _) =>
        {
            hub.Changed -= Update;
            hub.CancelSignIn();
        };
    }

    private void Update()
    {
        if (drawn != (hub.Account, hub.SignIn is not null)) Draw();
    }

    private void Draw()
    {
        drawn = (hub.Account, hub.SignIn is not null);
        if (hub.SignIn is not null) Content = new GitHubSignInView(hub);
        else if (!hub.Account.IsDone) Content = GitHubParts.Waiting("Checking…");
        else if (hub.Account.Problem is { } problem)
            Content = Ui.Column(12, GitHubParts.Problem(hub, problem),
                Ui.Button("Try Again", () => _ = hub.LoadAccount()).Align(HorizontalAlignment.Left));
        else if (hub.Account.Value is { } account)
            Content = Ui.Columns("*,auto,auto",
                Ui.Column(2, Ui.Text($"Signed in as {account.Login}").Id("github-account"),
                    account.UsesGh ? Ui.Caption("With the GitHub command’s sign-in") : null).Align(vertical: VerticalAlignment.Center),
                account.UsesGh ? null : GitHubParts.AccessButton(hub),
                Ui.Button("Disconnect…", () => _ = Disconnect()).Margin(8, 0, 0, 0).Id("github-disconnect"));
        else Content = new GitHubSignInView(hub);
    }

    private async Task Disconnect()
    {
        var question = Dialogs.Confirmation("Disconnect GitHub?",
            "Linked projects stop syncing until you connect again. Nothing is deleted, here or on GitHub.", "Disconnect", destructive: true);
        if (await Dialogs.ShowOver(this, question) == ContentDialogResult.Primary) await hub.Disconnect();
    }
}

/// Settings › GitHub: the linked projects, each with its repository and why it doesn't sync, if so.
internal sealed partial class GitHubProjectsView : UserControl
{
    private readonly AppModel model;

    public GitHubProjectsView(AppModel model)
    {
        this.model = model;
        IsTabStop = false;
        Draw();
        Loaded += (_, _) =>
        {
            model.GitHub.Changed += Draw;
            Draw();
        };
        Unloaded += (_, _) => model.GitHub.Changed -= Draw;
    }

    private void Draw()
    {
        var column = Ui.Column(10);
        foreach (var project in model.Projects)
        {
            if (model.GitHubLinkOf(project.Id) is not { } link) continue;
            column.Children.Add(Ui.Columns("auto,*,auto",
                Parts.ProjectIcon(project, 18).Margin(0, 0, 10, 0),
                Ui.Column(2, Ui.Text(project.Name),
                    link.Problem is { } problem ? Ui.Text(problem.Message, 12, null, Ui.Caution, wrap: true) : null),
                Ui.Caption(link.Repository).Margin(12, 0, 0, 0).Id($"github-project-{project.Key}")));
        }
        if (column.Children.Count == 0) column.Children.Add(Ui.Caption("No project is linked to a repository yet."));
        Content = column;
    }
}

/// The GitHub part of Project Settings: the linked repository, how its sync is doing, and what can be
/// done with it. `leave` saves the dialog and closes it; it answers false when that was refused.
internal sealed partial class ProjectGitHubView : UserControl
{
    private readonly AppModel model;
    private readonly Project project;
    private readonly Func<bool> leave;
    private readonly DispatcherTimer clock = new() { Interval = TimeSpan.FromSeconds(5) };
    private readonly TextBlock lastSync = Ui.Text("", 13, null, Ui.TextSecondary, wrap: true);
    private List<string> told = new();
    private (GitHubLink?, bool, List<string>)? drawn;

    public ProjectGitHubView(AppModel model, Project project, Func<bool> leave)
    {
        this.model = model;
        this.project = project;
        this.leave = leave;
        IsTabStop = false;
        lastSync.Id("project-github-status");
        clock.Tick += (_, _) => lastSync.Text = LastSync();
        Update();
        Loaded += (_, _) =>
        {
            model.GitHub.Changed += Update;
            Update();
            clock.Start();
        };
        Unloaded += (_, _) =>
        {
            model.GitHub.Changed -= Update;
            clock.Stop();
        };
    }

    private string LastSync() => model.GitHub.LastSync is { } at
        ? $"Up to date. Last sync {at.LocalDateTime.ToShortTimeString()}." : "Syncs about once a minute while Mugen is open.";

    private void Show(bool connectingAgain)
    {
        if (leave()) model.ShowGitHub(project, connectingAgain);
    }

    private void Update()
    {
        var link = model.GitHubLinkOf(project.Id);
        var now = (link, model.GitHub.Busy.Contains(project.Id), told);
        if (drawn == now) return;
        drawn = now;
        lastSync.Text = LastSync();
        // Taken out of the old drawing first: an element has one parent.
        Content = null;
        if (link is null)
        {
            Content = Ui.Column(8,
                Ui.Text("Link this project to a repository to import its issues and keep both sides the same.", 13, null, Ui.TextSecondary, wrap: true),
                Ui.Button("Choose Repository…", () => Show(false)).Id("project-github-choose"));
            return;
        }
        var isSyncing = now.Item2;
        var unlink = new Button { Content = "Unlink…", MinHeight = 32 }.Id("project-github-unlink");
        // A dialog can't open over a dialog, so this asks beside the button.
        var ask = new Flyout();
        ask.Content = Ui.Column(12,
            Ui.Text("Work items and issues stop following each other. Nothing is deleted, here or on GitHub.", 14, wrap: true).Width(280),
            Ui.Button("Unlink", () =>
            {
                ask.Hide();
                model.UnlinkGitHub(project);
            }).Id("project-github-unlink-confirm"));
        unlink.Flyout = ask;
        var import = Ui.Button("Import Issues…", () => Show(false)).Id("project-github-import");
        var sync = Ui.Button("Sync Now", () => _ = Sync()).Id("project-github-sync");
        var adds = new CheckBox { Content = "Add new issues by themselves", IsChecked = link.AddsNew }.Id("project-github-adds-new");
        // The dialog says first how many would come.
        adds.Click += (_, _) =>
        {
            if (adds.IsChecked != true) model.SetAddsNewIssues(project, false);
            else
            {
                adds.IsChecked = false;
                if (leave()) model.ShowGitHub(project, addingAll: true);
            }
        };
        var sends = new CheckBox { Content = "Send edited titles and notes to GitHub", IsChecked = link.SendsAll }
            .Tip("Status, labels, and whether you have an issue are always sent").Id("project-github-sends-all");
        var sendAsk = new Flyout();
        sendAsk.Content = Ui.Column(12,
            Ui.Text("Titles and notes you edited here replace those of the issues with the next sync. Everyone who can see the issues will see them.", 14, wrap: true).Width(280),
            Ui.Button("Send", () =>
            {
                sendAsk.Hide();
                model.SetSendsAllWords(project, true);
            }).Id("project-github-sends-confirm"));
        sends.Click += (_, _) =>
        {
            if (sends.IsChecked != true) model.SetSendsAllWords(project, false);
            else
            {
                sends.IsChecked = false;
                sendAsk.ShowAt(sends);
            }
        };
        unlink.IsEnabled = import.IsEnabled = sync.IsEnabled = adds.IsEnabled = sends.IsEnabled = !isSyncing;
        FrameworkElement status = lastSync;
        if (isSyncing) status = GitHubParts.Waiting("Syncing with GitHub…");
        else if (link.Problem is { } problem)
            status = Ui.Column(8, GitHubParts.Problem(model.GitHub, problem),
                problem.NeedsSignIn ? Ui.Button("Connect Again…", () => Show(true)).Id("project-github-connect") : null);
        else if (told.Count > 0) status = Ui.Text(string.Join("\n", told), 13, null, Ui.TextSecondary, wrap: true).Id("project-github-told");
        Content = Ui.Column(10,
            Ui.Row(4, Ui.Text(link.Repository).Id("project-github-repository"),
                Ui.IconButton("\uE8A7", "Open on GitHub", () => GitHubParts.OpenPage($"https://github.com/{link.Repository}"), 12)),
            status,
            Ui.Column(0, adds, sends),
            Ui.Row(8, import, sync, unlink));
    }

    private async Task Sync()
    {
        var lines = await model.SyncGitHub(project);
        told = lines ?? new List<string>();
        Update();
    }
}

/// The issue, pull request, and branch of a work item, in the task panel. Projects that use neither
/// GitHub nor Git don't see it.
internal static class TaskGitHub
{
    public static void Render(MainWindow shell, Border card, StackPanel rows, TaskItem task)
    {
        var model = shell.Model;
        var found = model.GitHubOf(task);
        var isLinked = model.GitHubLinkOf(task.ProjectId) is not null;
        var hasFolder = model.GitHub.ProjectsWithFolder.Contains(task.ProjectId);
        rows.Children.Clear();
        if (found is { Issue.Length: > 0 })
        {
            var gone = found.IsDisconnected
                ? Ui.Text("Out of reach", 12, null, Ui.Caution).Tip("The issue was deleted or moved, or Mugen may no longer use its repository.") : null;
            rows.Children.Add(Property("Issue", "\uEA3A", Ui.Row(8, Page(found.Issue, found.IssueUrl, "panel-github-issue"), gone)));
            if (found.People.Count > 0)
                rows.Children.Add(Property("On GitHub", PersonParts.Glyph, Ui.Text(found.Names, 13, wrap: true).Id("panel-github-people", found.Names)));
            if (found.IsHeld && task.AssigneeId is not null) rows.Children.Add(Held(model, task, found));
            if (found.HasOwnWords) rows.Children.Add(OwnWords(model, task));
        }
        else if (isLinked)
        {
            var isCreating = model.GitHub.Busy.Contains(task.Id);
            var create = Ui.Button(isCreating ? "Creating…" : "Create GitHub Issue…", () => model.TaskBecomingIssue = task).Id("panel-github-create");
            create.IsEnabled = !isCreating;
            rows.Children.Add(Property("Issue", "\uEA3A", create));
        }
        if (found?.Pull is { } pull)
            rows.Children.Add(Property("Pull request", "\uF003", Ui.Row(8, Page($"#{pull.Number}", pull.Url, "panel-github-pull"),
                GitHubParts.PullIcon(pull, 13), Ui.Text(pull.StateTitle, 13).Id("panel-github-pull-state"))));
        if (found is { Branch.Length: > 0 }) rows.Children.Add(Property("Branch", "\uE8B7", Branch(model, task, found)));
        else if (task.Status != TaskStatus.Done && (isLinked || hasFolder))
            rows.Children.Add(Property("Branch", "\uE8B7", hasFolder ? Start(model, task)
                : Ui.Button("Choose Git Folder…", () => _ = ChooseFolder(shell, task)).Tip("Start Work needs the project’s folder on this computer").Id("panel-git-folder")));
        if (model.CanStartAgent(task))
            rows.Children.Add(Property("Agent", AgentParts.Glyph, Ui.Button("Start with Agent…", () => model.TaskStartingAgent = task)
                .Tip("Read what an agent would be told, then start it in a terminal (Ctrl+Shift+B)").Id("panel-start-agent")));
        card.Visibility = rows.Children.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
    }

    /// The person took the item here, and isn't on its issue.
    private static Grid Held(AppModel model, TaskItem task, GitHubTask found)
    {
        var text = found.People.Count == 0
            ? "You’re not on the issue on GitHub. That needs write access to the repository."
            : $"You’re not on the issue on GitHub, because {found.Names} took it first.";
        return Ui.Columns("*,auto", Ui.Text(text, 12, null, Ui.TextSecondary, wrap: true).Id("panel-github-held"),
            found.People.Count == 0 ? null : Ui.Button("Join", () => model.Take(task, join: true)).Margin(8, 0, 0, 0).Id("panel-github-join"));
    }

    /// Title and notes are the person's own here: send them, or go back to the issue's.
    private static StackPanel OwnWords(AppModel model, TaskItem task)
    {
        var send = Ui.Button("Send to GitHub…", () => model.TaskSendingWords = task).Id("panel-github-send");
        var use = Ui.Button("Use GitHub’s", () => _ = model.UseGitHubWords(task)).Id("panel-github-use");
        send.IsEnabled = use.IsEnabled = !model.GitHub.Busy.Contains(task.Id);
        return Ui.Column(6, Ui.Text("Your title or notes differ from the issue’s. They stay here.", 12, null, Ui.TextSecondary, wrap: true),
            Ui.Row(8, send, use));
    }

    private static async Task ChooseFolder(MainWindow shell, TaskItem task)
    {
        if (shell.Model.ProjectOf(task) is { } project) await GitDialogs.Repository(shell, project);
    }

    private static Grid Property(string name, string glyph, FrameworkElement control) =>
        Ui.Columns("100,*", Ui.Row(6, Ui.Icon(glyph, 13, Ui.TextSecondary), Ui.Text(name, 13, null, Ui.TextSecondary)), control);

    private static Button Start(AppModel model, TaskItem task) =>
        Ui.Button("Start Work…", () => model.TaskStartingWork = task).Tip("Make a branch in a folder of its own (Ctrl+Alt+B)").Id("panel-start-work");

    private static Grid Branch(AppModel model, TaskItem task, GitHubTask found)
    {
        var name = Ui.Text(found.Branch, 12).Tip(found.Branch).Id("panel-branch", found.Branch);
        name.FontFamily = Ui.Mono;
        var copy = Ui.IconButton("\uE8C8", "Copy the branch’s name", () => GitHubParts.Copy(found.Branch), 12).Id("panel-branch-copy");
        FrameworkElement? open = found.HasFolder
            ? Ui.IconButton("\uE838", $"Open its folder, {found.Folder}", () => Explorer.Open(found.Folder), 12).Id("panel-branch-folder")
            : task.Status == TaskStatus.Done ? null
            : Start(model, task).Tip("Its folder is gone. Make it again from the branch.");
        return Ui.Columns("*,auto,auto", name, copy, open);
    }

    private static Button Page(string text, string address, string id)
    {
        var button = new Button { Content = Ui.Row(6, Ui.Text(text, 13), Ui.Icon("\uE8A7", 11)), IsEnabled = address.Length > 0 }
            .Tip(address).Id(id, text);
        button.Click += (_, _) => GitHubParts.OpenPage(address);
        button.ContextFlyout = Ui.Menu(Ui.Item("Copy Link", () => GitHubParts.Copy(address), "\uE8C8"));
        return button;
    }
}
