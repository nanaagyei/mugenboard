namespace OpenBoard.Core;

/// What a person does with GitHub from the window: linking and importing, Sync Now, Create GitHub
/// Issue, and Start Work.
public sealed partial class AppModel
{
    public GitHubModel GitHub { get; }

    private Project? gitHubProject;
    /// The project whose GitHub dialog is open: signing in, choosing a repository, or its issues.
    public Project? GitHubProject
    {
        get => gitHubProject;
        set { if (Set(ref gitHubProject, value) && value is not null) Opened(Presentation.GitHub); }
    }

    private TaskItem? taskStartingWork;
    public TaskItem? TaskStartingWork
    {
        get => taskStartingWork;
        set { if (Set(ref taskStartingWork, value) && value is not null) Opened(Presentation.StartWork); }
    }

    private TaskItem? taskBecomingIssue;
    public TaskItem? TaskBecomingIssue
    {
        get => taskBecomingIssue;
        set { if (Set(ref taskBecomingIssue, value) && value is not null) Opened(Presentation.CreateIssue); }
    }

    private string? gitHubNotice;
    /// What Sync with GitHub from a menu did.
    public string? GitHubNotice
    {
        get => gitHubNotice;
        set { if (Set(ref gitHubNotice, value) && value is not null) Opened(Presentation.GitHubNotice); }
    }

    public void ShowGitHub(Project project, bool connectingAgain = false)
    {
        GitHubProject = project;
        if (connectingAgain) _ = GitHub.Connect();
    }

    public GitHubLink? GitHubLinkOf(string? projectId) => projectId is null ? null : GitHub.Links.GetValueOrDefault(projectId);

    public GitHubTask? GitHubOf(TaskItem task) => GitHub.Tasks.GetValueOrDefault(task.Id);

    public bool CanSyncGitHub(Project? project) =>
        project is not null && GitHubLinkOf(project.Id) is not null && !GitHub.Busy.Contains(project.Id);

    /// Syncs now. Returns what it did, a line each, or nothing when it failed, which is shown.
    public async Task<List<string>?> SyncGitHub(Project project)
    {
        List<string>? lines = null;
        await WhileBusy(project.Id, project, async () => lines = await GitHub.Sync(project.Id));
        return lines is { Count: 0 } ? new List<string> { "Everything is the same on both sides." } : lines;
    }

    /// Sync from the menu bar or Ctrl+K, which says what it did in a message.
    public async Task SyncGitHubAndTell(Project project)
    {
        if (await SyncGitHub(project) is { } lines) GitHubNotice = string.Join("\n", lines);
    }

    public void UnlinkGitHub(Project project)
    {
        Attempt(() => GitHub.Unlink(project.Id));
        Reload();
    }

    /// A finished item can still get an issue; it is made closed.
    public bool CanCreateGitHubIssue(TaskItem? task) =>
        task is not null && GitHubLinkOf(task.ProjectId) is not null && !GitHub.Busy.Contains(task.Id)
        && string.IsNullOrEmpty(GitHubOf(task)?.Issue);

    public Task CreateGitHubIssue(TaskItem task) =>
        WhileBusy(task.Id, ProjectOf(task), () => GitHub.CreateIssue(task.Id));

    /// Work can start on an open item of a project with a local folder, and again once the branch's
    /// folder was removed.
    public bool CanStartWork(TaskItem? task) =>
        task is not null && task.Status != TaskStatus.Done && GitHub.ProjectsWithFolder.Contains(task.ProjectId)
        && GitHubOf(task) is not { Branch.Length: > 0, HasFolder: true };

    private async Task WhileBusy(string id, Project? project, Func<Task> work)
    {
        if (!GitHub.Busy.Add(id)) return;
        GitHub.Notify();
        GitHubProblem? problem = null;
        try { await work(); }
        catch (CoreException error) { problem = GitHub.Explain(error); }
        GitHub.Busy.Remove(id);
        Reload();
        GitHub.Notify();
        if (problem is null) return;
        // When signing in is the way out, the project's dialog offers it.
        if (problem.NeedsSignIn && project is not null && OpenPresentation is null) ShowGitHub(project);
        else ErrorMessage = problem.Message;
    }

    private void ReloadGitHub() => GitHub.Reload(Projects.Select(project => project.Id).ToList(),
        destination.ProjectId is { } id ? new[] { id } : Projects.Select(project => project.Id).ToArray());
}
