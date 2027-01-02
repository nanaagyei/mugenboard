namespace OpenBoard.Core;

/// Why something with GitHub failed, in words for a screen, and what would help.
public sealed record GitHubProblem
{
    public string Message { get; init; } = "";
    /// Mugen may not use the repository: offer `GitHubModel.AccessUrl`.
    public bool NeedsAccess { get; init; }
    public bool NeedsSignIn { get; init; }
}

public sealed record GitHubAccount
{
    public string Login { get; init; } = "";
    /// Signed in through the `gh` command, which has no list of chosen repositories.
    public bool UsesGh { get; init; }
}

public sealed record GitHubCode
{
    public string Code { get; init; } = "";
    public string Url { get; init; } = "";
    /// Seconds, like `Interval`.
    public int ExpiresIn { get; init; }
    public int Interval { get; init; }
}

public sealed record GitHubRepository
{
    public string Name { get; init; } = "";
    public bool IsPrivate { get; init; }
}

public sealed record GitHubIssue
{
    public long Number { get; init; }
    public string Title { get; init; } = "";
    public List<string> Labels { get; init; } = new();
    /// Who has it on GitHub, by login.
    public List<string> People { get; init; } = new();
}

public sealed record GitHubPreview
{
    public string Repository { get; init; } = "";
    public List<GitHubIssue> Issues { get; init; } = new();
    /// Open issues left out because a task has them already.
    public int AlreadyLinked { get; init; }
}

/// A project's repository, and why its last sync failed, if it did.
public sealed record GitHubLink
{
    public string Repository { get; init; } = "";
    public GitHubProblem? Problem { get; init; }
    /// Issues opened from now on become work items by themselves.
    public bool AddsNew { get; init; }
    /// Edited titles and notes go to GitHub too, not only how the work goes.
    public bool SendsAll { get; init; }
}

public enum GitHubPullState { Draft, Open, ChangesRequested, Approved, Merged, Closed }

public sealed record GitHubPull
{
    public long Number { get; init; }
    public string Title { get; init; } = "";
    public string Url { get; init; } = "";
    public GitHubPullState State { get; init; }

    public string StateTitle => State == GitHubPullState.ChangesRequested ? "Changes requested" : State.ToString();
}

/// What a task has on GitHub and in Git.
public sealed record GitHubTask
{
    /// `#24`, or empty.
    public string Issue { get; init; } = "";
    public string IssueUrl { get; init; } = "";
    /// The issue was deleted, moved, or went out of reach.
    public bool IsDisconnected { get; init; }
    /// Who has the issue on GitHub, by login.
    public List<string> People { get; init; } = new();
    /// The person signed in here is one of them.
    public bool IsMine { get; init; }
    /// The person took it here, but isn't on the issue: someone else was first, or they may not.
    public bool IsHeld { get; init; }
    /// Title or notes differ from the issue's, and the project keeps them here.
    public bool HasOwnWords { get; init; }
    public GitHubPull? Pull { get; init; }
    /// Empty until work was started.
    public string Branch { get; init; } = "";
    public string Folder { get; init; } = "";

    /// Whether the branch's folder is still where it was made.
    public bool HasFolder => Folder.Length > 0 && Directory.Exists(Folder);

    /// `#24 · Approved`: the issue, or the pull request when there is none, and how far it is. Nothing
    /// for a task with only a branch.
    public string? Chip => Pull is { } pull ? $"{(Issue.Length == 0 ? $"#{pull.Number}" : Issue)} · {pull.StateTitle}"
        : Issue.Length == 0 ? null : Issue;

    /// `@kofi, @efua`.
    public string Names => NamesOf(People);

    public static string NamesOf(IEnumerable<string> logins) => string.Join(", ", logins.Select(login => $"@{login}"));

    /// `@kofi +1` on a card: who has the issue on GitHub. `isMine` is a card that shows the person here
    /// as its assignee already, who isn't said twice.
    public string? PeopleChip(bool isMine)
    {
        var others = People.Count - (isMine && IsMine ? 1 : 0);
        if (others <= 0) return null;
        // The core puts the person here last, so the first is someone else whenever there is one.
        return others == 1 ? $"@{People[0]}" : $"@{People[0]} +{others - 1}";
    }

    /// Lists are compared by what is in them: a reload that changed nothing must not redraw the cards.
    public bool Equals(GitHubTask? other) => other is not null
        && (Issue, IssueUrl, IsDisconnected, IsMine, IsHeld, HasOwnWords, Pull, Branch, Folder)
            .Equals((other.Issue, other.IssueUrl, other.IsDisconnected, other.IsMine, other.IsHeld, other.HasOwnWords, other.Pull, other.Branch, other.Folder))
        && People.SequenceEqual(other.People);

    public override int GetHashCode() => HashCode.Combine(Issue, Branch, People.Count);
}

/// Something asked of GitHub, for a view that shows each step of it.
public sealed record Asked<T>(bool IsDone, T? Value = null, GitHubProblem? Problem = null) where T : class
{
    public static readonly Asked<T> Waiting = new(false);
}

/// Signing in, from asking for a code until it was entered on GitHub.
public sealed record GitHubSignIn(string Working, GitHubCode? Code = null, GitHubProblem? Problem = null);

/// Which of a repository's issues an import takes: those with the chosen label, less the ones unticked.
public sealed class IssueChoice
{
    public string? Label { get; set; }
    public HashSet<long> Skipped { get; } = new();

    public List<GitHubIssue> Shown(IEnumerable<GitHubIssue> issues) =>
        issues.Where(issue => Label is null || issue.Labels.Contains(Label)).ToList();

    public List<GitHubIssue> Chosen(IEnumerable<GitHubIssue> issues) =>
        Shown(issues).Where(issue => !Skipped.Contains(issue.Number)).ToList();

    public void Tick(long number, bool ticked)
    {
        if (ticked) Skipped.Remove(number); else Skipped.Add(number);
    }

    /// Ticks or unticks every issue in the list. One hidden by the label keeps its tick.
    public void TickAll(IEnumerable<GitHubIssue> issues, bool ticked)
    {
        foreach (var issue in Shown(issues)) Tick(issue.Number, ticked);
    }

    public static List<string> Labels(IEnumerable<GitHubIssue> issues) =>
        issues.SelectMany(issue => issue.Labels).Distinct().Order(StringComparer.CurrentCultureIgnoreCase).ToList();

    public static string Count(int number) => number == 1 ? "1 Issue" : $"{number} Issues";
}

/// GitHub as the window shows it: who is signed in, which projects are linked, and what each task has
/// there. The rules live in the core, which also does the sync once a minute; what reaches GitHub or
/// runs Git goes through `ProjectStore.RunAsync`.
public sealed class GitHubModel
{
    /// Where a person chooses which repositories Mugen may use.
    public string AccessUrl { get; }

    private readonly ProjectStore store;
    private CancellationTokenSource? signingIn;
    private int accountsAsked, repositoriesAsked, previewsAsked;

    public GitHubModel(ProjectStore store)
    {
        this.store = store;
        AccessUrl = store.GitHub<string>("access_url");
    }

    /// Waiting until it was read; a done one with neither value nor problem is signed out.
    public Asked<GitHubAccount> Account { get; private set; } = Asked<GitHubAccount>.Waiting;
    public GitHubSignIn? SignIn { get; private set; }
    public Asked<List<GitHubRepository>> Repositories { get; private set; } = Asked<List<GitHubRepository>>.Waiting;
    /// The open issues of the project whose dialog is open.
    public Asked<GitHubPreview> Preview { get; private set; } = Asked<GitHubPreview>.Waiting;

    /// By project, for projects linked to a repository.
    public IReadOnlyDictionary<string, GitHubLink> Links { get; private set; } = new Dictionary<string, GitHubLink>();
    /// By task, for tasks with an issue, a pull request, or a branch.
    public IReadOnlyDictionary<string, GitHubTask> Tasks { get; private set; } = new Dictionary<string, GitHubTask>();
    /// Projects with a local folder, which Start Work needs.
    public IReadOnlySet<string> ProjectsWithFolder { get; private set; } = new HashSet<string>();
    /// Projects being synced and tasks an issue is being made for.
    public HashSet<string> Busy { get; } = new();

    public event Action? Changed;

    /// Counts the changes to `Links`, `Tasks`, and `ProjectsWithFolder`, so a view knows to draw again.
    public int Revision { get; private set; }

    public bool IsSignedIn => Account.Value is not null;

    public void Notify() => Changed?.Invoke();

    /// Reads a failure of the core for a screen.
    public GitHubProblem Explain(CoreException error)
    {
        try { return store.GitHub<GitHubProblem>("explain", new { message = error.UserMessage }); }
        catch (CoreException) { return new GitHubProblem { Message = error.UserMessage }; }
    }

    /// Reads what the store knows about GitHub. `shown` are the projects whose tasks are on screen.
    public void Reload(IReadOnlyCollection<string> projects, IReadOnlyCollection<string> shown)
    {
        Dictionary<string, GitHubLink> links;
        Dictionary<string, GitHubTask> tasks;
        HashSet<string> folders;
        try
        {
            links = store.GitHub<Dictionary<string, GitHubLink>>("links", new { project_ids = projects });
            tasks = store.GitHub<Dictionary<string, GitHubTask>>("tasks", new { project_ids = shown });
            folders = projects.Where(id => store.Repository(id).Length > 0).ToHashSet();
        }
        catch (CoreException) { return; }
        if (Same(links, Links) && Same(tasks, Tasks) && folders.SetEquals(ProjectsWithFolder)) return;
        (Links, Tasks, ProjectsWithFolder) = (links, tasks, folders);
        Revision++;
        Notify();
    }

    private static bool Same<T>(IReadOnlyDictionary<string, T> one, IReadOnlyDictionary<string, T> other) =>
        one.Count == other.Count && one.All(pair => other.TryGetValue(pair.Key, out var value) && Equals(pair.Value, value));

    /// Reads who is signed in. Only screens that show it ask: it opens the password store.
    public async Task LoadAccount()
    {
        var asked = ++accountsAsked;
        // `null` when nobody is signed in.
        var found = await Ask(async () =>
        {
            var answer = await store.RunAsync<System.Text.Json.JsonElement>("github_account");
            return answer.ValueKind == System.Text.Json.JsonValueKind.Object ? Json.Read<GitHubAccount>(answer.GetRawText()) : null;
        });
        if (asked != accountsAsked) return;
        Account = found;
        Notify();
    }

    /// Asks for a code, shows it, and waits until it was entered on GitHub.
    public Task Connect() => SigningIn("Asking GitHub for a code…", async cancel =>
    {
        var code = await store.RunAsync<GitHubCode>("github_begin_sign_in");
        if (cancel.IsCancellationRequested) return;
        SignIn = new GitHubSignIn("Waiting for you to enter it…", code);
        Notify();
        var clock = System.Diagnostics.Stopwatch.StartNew();
        int? wait = code.Interval;
        while (wait is { } seconds)
        {
            await Task.Delay(TimeSpan.FromSeconds(seconds), cancel);
            if (clock.Elapsed.TotalSeconds > code.ExpiresIn)
                throw new CoreException(CoreErrorKind.InvalidInput, "The code expired before it was entered.");
            var answer = await store.RunAsync<System.Text.Json.JsonElement>("github_poll_sign_in");
            cancel.ThrowIfCancellationRequested();
            wait = answer.ValueKind == System.Text.Json.JsonValueKind.Number ? answer.GetInt32() : null;
        }
    });

    /// Signs in the way the `gh` command on this computer is signed in.
    public Task ConnectWithGh() =>
        SigningIn("Asking the GitHub command…", _ => store.RunAsync<bool>("github_sign_in_with_gh"));

    private async Task SigningIn(string working, Func<CancellationToken, Task> work)
    {
        signingIn?.Cancel();
        var own = signingIn = new CancellationTokenSource();
        SignIn = new GitHubSignIn(working);
        Notify();
        GitHubSignIn? after = null;
        try
        {
            await work(own.Token);
            if (!own.IsCancellationRequested) await LoadAccount();
        }
        catch (OperationCanceledException) { }
        catch (CoreException error) { after = new GitHubSignIn("", Problem: Explain(error)); }
        // Closed, or asked again meanwhile.
        if (own.IsCancellationRequested) return;
        SignIn = after;
        Notify();
    }

    public void CancelSignIn()
    {
        signingIn?.Cancel();
        if (SignIn is null) return;
        SignIn = null;
        Notify();
    }

    public async Task Disconnect()
    {
        try
        {
            await store.RunAsync<bool>("github_sign_out");
            Repositories = Asked<List<GitHubRepository>>.Waiting;
            Preview = Asked<GitHubPreview>.Waiting;
            await LoadAccount();
        }
        catch (CoreException error)
        {
            Account = new Asked<GitHubAccount>(true, Problem: Explain(error));
            Notify();
        }
    }

    public async Task LoadRepositories()
    {
        var asked = ++repositoriesAsked;
        Repositories = Asked<List<GitHubRepository>>.Waiting;
        Notify();
        var found = await Ask(async () => await store.RunAsync<List<GitHubRepository>>("github_repositories"));
        if (asked != repositoriesAsked) return;
        Repositories = found;
        Notify();
    }

    public async Task LoadPreview(string projectId)
    {
        var asked = ++previewsAsked;
        Preview = Asked<GitHubPreview>.Waiting;
        Notify();
        var found = await Ask(async () => await store.RunAsync<GitHubPreview>("github_preview", new { project_id = projectId }));
        if (asked != previewsAsked) return;
        Preview = found;
        Notify();
    }

    /// When the once-a-minute sync last found every linked project the same as GitHub.
    public DateTimeOffset? LastSync
    {
        get
        {
            try
            {
                var at = store.Hub<System.Text.Json.JsonElement>("github_checked");
                return at.ValueKind == System.Text.Json.JsonValueKind.Number ? DateTimeOffset.FromUnixTimeMilliseconds(at.GetInt64()) : null;
            }
            catch (CoreException) { return null; }
        }
    }

    // These throw a `CoreException`; `Explain` says it in words for the screen.

    public Task Link(string projectId, string repository) =>
        store.RunAsync<bool>("github_link", new { project_id = projectId, repository });

    /// Makes a project for a repository and links them. Answers the project's id.
    public Task<string> AddProject(string repository) => store.RunAsync<string>("github_add_project", new { repository });

    /// Imports the issues with these numbers from the last preview, all or none.
    public Task<int> Import(string projectId, IEnumerable<long> numbers) =>
        store.RunAsync<int>("github_import", new { project_id = projectId, numbers });

    /// What it did, a line each; nothing when both sides were the same already.
    public Task<List<string>> Sync(string projectId) =>
        store.RunAsync<List<string>>("github_sync", new { project_id = projectId });

    public Task CreateIssue(string taskId) => store.RunAsync<bool>("github_create_issue", new { task_id = taskId });

    /// Makes the branch and its folder, and moves the task to In Progress. Returns the folder.
    public Task<string> StartWork(string taskId, string branch, bool offline) =>
        store.RunAsync<string>("github_start_work", new { task_id = taskId, branch, offline });

    public string SuggestedBranch(string taskId) => store.GitHub<string>("suggested_branch", new { task_id = taskId });

    public void SetAddsNew(string projectId, bool on) => store.GitHub<bool>("set_adds_new", new { project_id = projectId, on });

    public void SetSendsAll(string projectId, bool on) => store.GitHub<bool>("set_sends_all", new { project_id = projectId, on });

    /// Assigns the task to the person here. Names who has its issue on GitHub instead, and assigns
    /// nothing, unless they `join` them.
    public List<string> AssignMe(string taskId, bool join) => store.GitHub<List<string>>("assign_me", new { task_id = taskId, join });

    /// Replaces the issue's title and description with the ones here.
    public Task SendWords(string taskId) => store.RunAsync<bool>("github_send_words", new { task_id = taskId });

    public Task UseGitHubWords(string taskId) => store.RunAsync<bool>("github_use_github_words", new { task_id = taskId });

    public void Unlink(string projectId) => store.GitHub<bool>("unlink", new { project_id = projectId });

    private async Task<Asked<T>> Ask<T>(Func<Task<T?>> question) where T : class
    {
        try { return new Asked<T>(true, await question()); }
        catch (CoreException error) { return new Asked<T>(true, Problem: Explain(error)); }
    }
}
