namespace OpenBoard.Core;

/// How to start an agent. Each word is one argument; no shell reads any of it.
public sealed record AgentProfile
{
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    public string Program { get; init; } = "";
    public List<string> Version { get; init; } = new();
    public List<string> Open { get; init; } = new();
    public List<string> Headless { get; init; } = new();
    public List<string> Resume { get; init; } = new();
}

public enum AgentToolState { Installed, Missing, NotWorking }

/// An agent as found on this computer.
public sealed record AgentTool
{
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    public AgentToolState State { get; init; }
    public string Version { get; init; } = "";
    public string Program { get; init; } = "";
    public string Problem { get; init; } = "";
    /// Added by the person, so it can be removed.
    public bool IsCustom { get; init; }

    /// What its row says under the name.
    public string Status => State switch
    {
        AgentToolState.Installed => Version.Length == 0 ? "Installed" : $"Installed, version {Version}",
        AgentToolState.Missing => "Not found on this computer",
        _ => Problem,
    };
}

/// A command of the person's own while it's being typed. Arguments are one per line, so nothing has to
/// be quoted.
public sealed class AgentDraft
{
    public string Name { get; set; } = "";
    public string Program { get; set; } = "";
    public string Open { get; set; } = "{brief}";
    public string Headless { get; set; } = "";
    public string Resume { get; set; } = "";
    public string Version { get; set; } = "";

    public bool IsComplete => !string.IsNullOrWhiteSpace(Name) && !string.IsNullOrWhiteSpace(Program);

    public AgentProfile Profile => new()
    {
        Name = Name, Program = Program, Version = Words(Version), Open = Words(Open), Headless = Words(Headless), Resume = Words(Resume),
    };

    /// A text box breaks lines with `\r`.
    public static List<string> Words(string text) =>
        text.Split('\r', '\n').Select(line => line.Trim()).Where(line => line.Length > 0).ToList();
}

/// What the person chose in Start with Agent. The brief is sent as it was shown there.
public sealed record AgentStart(string TaskId, string Agent, string Branch, bool Offline, string Brief);

public enum AgentRunState { Starting, Working, Waiting, Review, Done, Stopped, Failed, Lost }

public enum AgentCheckSummary { None, Due, Running, Held, Passed, Failed }

public enum AgentCheckState { Waiting, Running, Passed, Failed, TimedOut }

public enum AgentFileChange { Added, Changed, Deleted }

public enum AgentDiffKind { Same, Added, Removed, Gap }

/// One start of an agent, with its resumes.
public sealed record AgentRun
{
    public string Id { get; init; } = "";
    public string TaskId { get; init; } = "";
    public string Agent { get; init; } = "";
    public AgentRunState State { get; init; }
    public string Branch { get; init; } = "";
    public string Folder { get; init; } = "";
    public long StartedAt { get; init; }
    public long? EndedAt { get; init; }
    /// What the agent said it did, or what went wrong.
    public string Summary { get; init; } = "";
    /// The end of the last note it wrote on the task.
    public string Note { get; init; } = "";
    /// The first words of what it said last, for a card or a list.
    public string Gist { get; init; } = "";
    public bool IsRunning { get; init; }
    /// It waits for the person: an answer, a look, or a decision to go on.
    public bool NeedsYou { get; init; }
    public bool CanResume { get; init; }
    public AgentCheckSummary Checks { get; init; }
    /// How long it was open in all, in words. Empty while it is open.
    public string Usage { get; init; } = "";

    /// What it said last: its summary once it ended, its note until then.
    public string Words => Summary.Length == 0 ? Note : Summary;
    public DateTimeOffset Start => DateTimeOffset.FromUnixTimeMilliseconds(StartedAt);
    public bool HasFolder => Folder.Length > 0 && Directory.Exists(Folder);
    public bool IsAtWork => IsRunning || State == AgentRunState.Starting;

    /// How long it has run at `now`, or ran until it ended, when that is known.
    public string? Length(DateTimeOffset now) =>
        IsRunning ? Span(now - Start) : EndedAt is { } end ? Span(TimeSpan.FromMilliseconds(end - StartedAt)) : null;

    /// "12 min", "3 h", "2 d".
    public static string Span(TimeSpan time) => (int)Math.Max(0, time.TotalMinutes) switch
    {
        0 => "under a minute",
        < 60 and var minutes => $"{minutes} min",
        < 1440 and var minutes => $"{minutes / 60} h",
        var minutes => $"{minutes / 1440} d",
    };

    /// What a card says of it: how long it has worked, or what it waits for.
    public string Chip(DateTimeOffset now) => $"{Agent} · " + State switch
    {
        AgentRunState.Working => Span(now - Start),
        AgentRunState.Review when Checks.Title() is { } checks => $"{State.Title()} · {checks.ToLowerInvariant()}",
        _ => State.Title(),
    };
}

public sealed record AgentRunFile
{
    public string Path { get; init; } = "";
    public AgentFileChange Change { get; init; }
}

/// What an agent that says it's finished did.
public sealed record AgentReview
{
    public string RunId { get; init; } = "";
    public string TaskId { get; init; } = "";
    public string Agent { get; init; } = "";
    public string Branch { get; init; } = "";
    public string Folder { get; init; } = "";
    public string Summary { get; init; } = "";
    /// What others changed in the title and notes since the agent started: lines that went and that came.
    public List<AgentDiffLine> TaskChanges { get; init; } = new();
    public List<AgentReviewFile> Files { get; init; } = new();
    public List<AgentCheck> Checks { get; init; } = new();
    /// Files the agent changed that say what the checks do.
    public List<string> ChangedChecks { get; init; } = new();
    /// How many files have changes that aren't committed.
    public int Uncommitted { get; init; }
    /// What a commit of those would say.
    public string Message { get; init; } = "";

    public bool ChecksWait => Checks.Any(check => check.State == AgentCheckState.Waiting);
    public bool ChecksRun => Checks.Any(check => check.State == AgentCheckState.Running);

    /// The changes as the start of a comment, for the person to edit. Empty when there are none.
    public string ChangesAsComment => TaskChanges.Count == 0 ? "" : "The task changed while you worked:\n"
        + string.Concat(TaskChanges.Select(line => $"- {(line.Kind == AgentDiffKind.Removed ? "Not any more" : "New")}: {line.Text}\n"));

    /// What the person agrees to before the folder goes.
    public string DiscardMessage
    {
        get
        {
            var lost = Uncommitted switch
            {
                0 => "Everything in it is committed.",
                1 => "Changes in 1 file aren’t committed and are lost for good.",
                _ => $"Changes in {Uncommitted} files aren’t committed and are lost for good.",
            };
            return $"The branch’s folder is removed. {lost} The branch {Branch} stays, with its commits.";
        }
    }
}

public sealed record AgentReviewFile
{
    public string Path { get; init; } = "";
    public AgentFileChange Change { get; init; }
    public int Added { get; init; }
    public int Removed { get; init; }
    /// Why its lines aren't shown, or empty.
    public string Skipped { get; init; } = "";
}

public sealed record AgentCheck
{
    public string Command { get; init; } = "";
    public AgentCheckState State { get; init; }
    public string Output { get; init; } = "";
    public long? Seconds { get; init; }

    public string Status => Seconds is { } seconds ? $"{State.Title()} in {seconds} s" : State.Title();
}

public sealed record AgentDiffLine
{
    public AgentDiffKind Kind { get; init; }
    public int Number { get; init; }
    public string Text { get; init; } = "";
}

public static class AgentNames
{
    public static string Title(this AgentRunState state) => state switch
    {
        AgentRunState.Waiting => "Waiting for you",
        AgentRunState.Review => "Ready for review",
        AgentRunState.Failed => "Didn’t start",
        AgentRunState.Lost => "Ended unexpectedly",
        _ => state.ToString(),
    };

    /// "Checks failed", or nothing for a project without checks.
    public static string? Title(this AgentCheckSummary checks) => checks switch
    {
        AgentCheckSummary.None => null,
        AgentCheckSummary.Due or AgentCheckSummary.Running => "Checks running",
        AgentCheckSummary.Held => "Checks not run",
        AgentCheckSummary.Passed => "Checks passed",
        _ => "Checks failed",
    };

    public static string Title(this AgentCheckState state) => state switch
    {
        AgentCheckState.Waiting => "Not run",
        AgentCheckState.Running => "Running…",
        AgentCheckState.TimedOut => "Took too long",
        _ => state.ToString(),
    };
}

/// The AI tools on this computer as the window shows them, and every start of one. The rules live in
/// the core. What starts programs or asks Git goes through `ProjectStore.RunAsync`, and tools are looked
/// for only when a screen shows them.
public sealed partial class AgentsModel
{
    private readonly ProjectStore store;
    private int looks;
    private long minute = Environment.TickCount64 / 60_000;
    /// Finished runs whose checks this window started, each once.
    private readonly HashSet<string> checkedRuns = new();

    public AgentsModel(ProjectStore store)
    {
        this.store = store;
        Reload();
        ReloadRuns();
    }

    public IReadOnlyList<AgentTool> Tools { get; private set; } = Array.Empty<AgentTool>();
    public IReadOnlyList<AgentProfile> Profiles { get; private set; } = Array.Empty<AgentProfile>();
    public string? DefaultId { get; private set; }
    public bool IsLooking { get; private set; }
    /// The command that opens a terminal; empty for Windows Terminal, or a console window without it.
    public string Terminal { get; private set; } = "";
    /// Whether moving an item to In Progress asks about starting an agent.
    public bool OffersStart { get; private set; }
    public string? Problem { get; private set; }
    /// Every start of an agent on this computer, those that wait for the person first.
    public IReadOnlyList<AgentRun> Runs { get; private set; } = Array.Empty<AgentRun>();
    /// Runs whose terminal is being opened again.
    public HashSet<string> Resuming { get; } = new();
    /// Counts the changes to `Runs`, `Resuming`, and `Queue`, so a view knows to draw again.
    public int Revision { get; private set; }

    public event Action? Changed;

    private T Ask<T>(string operation, object? args = null) => store.Agents<T>(operation, args);

    /// An answer that may be `null`.
    private string? AskId(string operation, object? args = null) =>
        Ask<System.Text.Json.JsonElement>(operation, args) is { ValueKind: System.Text.Json.JsonValueKind.String } id ? id.GetString() : null;

    /// Reads the names and the choices, which takes no looking around.
    public void Reload()
    {
        try
        {
            Profiles = Ask<List<AgentProfile>>("profiles");
            DefaultId = AskId("default");
            Terminal = Ask<string>("terminal");
            OffersStart = Ask<bool>("offers_start");
        }
        catch (CoreException error) { Problem = error.UserMessage; }
    }

    /// Looks for every agent. `again` forgets where they were found last time.
    public async Task Look(bool again)
    {
        var round = ++looks;
        IsLooking = true;
        Changed?.Invoke();
        IReadOnlyList<AgentTool>? found = null;
        string? problem = null;
        try { found = await store.RunAsync<List<AgentTool>>("agent_find", new { again }); }
        catch (CoreException error) { problem = error.UserMessage; }
        // Asked again meanwhile, or the window closed.
        if (round != looks) return;
        (Tools, Problem, IsLooking) = (found ?? Tools, problem, false);
        Reload();
        Changed?.Invoke();
    }

    private void Change(Action work)
    {
        Problem = null;
        try { work(); }
        catch (CoreException error) { Problem = error.UserMessage; }
        Reload();
        Changed?.Invoke();
    }

    public void SetDefault(string? id) => Change(() => Ask<bool>("set_default", new { id }));
    public void SetTerminal(string terminal) => Change(() => Ask<bool>("set_terminal", new { terminal }));
    public void SetOffersStart(bool offers) => Change(() => Ask<bool>("set_offers_start", new { offers }));

    /// Throws when the core refuses it.
    public void Add(AgentDraft draft)
    {
        Ask<AgentProfile>("save_profile", new { profile = draft.Profile });
        Reload();
    }

    public void Remove(AgentTool tool) => Change(() =>
    {
        Ask<bool>("remove_profile", new { id = tool.Id });
        Tools = Tools.Where(one => one.Id != tool.Id).ToList();
    });

    /// "Claude Code", or nothing for an agent that is gone.
    public string? Name(string? id) => Profiles.FirstOrDefault(profile => profile.Id == id)?.Name;

    // A project's own choices. All of them stay on this computer. The setters throw a `CoreException`.

    public string? AgentOf(string projectId) => AskId("project", new { project_id = projectId });
    public void SetAgent(string projectId, string? id) => Ask<bool>("set_project", new { project_id = projectId, id });
    public string BriefLines(string projectId) => Ask<string>("project_brief", new { project_id = projectId });
    public void SetBriefLines(string projectId, string lines) =>
        Ask<bool>("set_project_brief", new { project_id = projectId, lines = Plain(lines) });
    public string Checks(string projectId) => Ask<string>("project_checks", new { project_id = projectId });
    public void SetChecks(string projectId, string lines) =>
        Ask<bool>("set_project_checks", new { project_id = projectId, lines = Plain(lines) });

    private static string Plain(string text) => text.Replace("\r\n", "\n").Replace('\r', '\n');

    // Starting

    public string? Suggested(string projectId) => AskId("suggested", new { project_id = projectId });

    /// What the agent will be told. It asks Git about the branch.
    public Task<string> Brief(string taskId, string agent, string branch) =>
        store.RunAsync<string>("agent_brief", new { task_id = taskId, agent, branch });

    /// Makes the branch's folder and opens a terminal there with the agent. Only for something the
    /// person just did here.
    public Task Start(AgentStart start) => store.RunAsync<bool>("agent_start", new { start });

    // Runs

    public void ReloadRuns()
    {
        List<AgentRun> found;
        var isNew = ReloadQueue();
        try { found = Ask<List<AgentRun>>("runs", new { task_id = (string?)null }); }
        catch (CoreException) { found = Runs.ToList(); }
        if (!found.SequenceEqual(Runs))
        {
            Runs = found;
            isNew = true;
        }
        if (isNew) Revise();
        // One that can't run at all must not be tried each second.
        foreach (var run in found.Where(run => run.Checks == AgentCheckSummary.Due))
            if (checkedRuns.Add($"{run.Id} {run.EndedAt} {run.Summary}")) _ = RunDueChecks(run);
    }

    private async Task RunDueChecks(AgentRun run)
    {
        try { await RunChecks(run, byHand: false); }
        catch (CoreException) { }
        ReloadRuns();
    }

    internal void Revise()
    {
        Revision++;
        Changed?.Invoke();
    }

    /// An agent whose terminal was closed can't write that down, so while one runs this looks again.
    /// Called once a second.
    public void Watch()
    {
        var now = Environment.TickCount64 / 60_000;
        // How long they have been at it shows on cards.
        if (now != minute && Runs.Any(run => run.IsRunning)) Revise();
        minute = now;
        if (Queue.IsGoing || Queue.AtWork > 0
            || Runs.Any(run => run.IsAtWork || run.Checks is AgentCheckSummary.Due or AgentCheckSummary.Running)) ReloadRuns();
    }

    public List<AgentRun> RunsOn(string taskId) =>
        Runs.Where(run => run.TaskId == taskId).OrderByDescending(run => run.StartedAt).ToList();

    /// The item's newest run, while there is something to say about it.
    public AgentRun? Current(TaskItem task) => Current(Runs, task);

    public static AgentRun? Current(IEnumerable<AgentRun> runs, TaskItem task)
    {
        var run = runs.Where(run => run.TaskId == task.Id).MaxBy(run => run.StartedAt);
        if (run is null or { State: AgentRunState.Done or AgentRunState.Stopped }) return null;
        // Another agent may have the item by now, one that wasn't started from here.
        return task.AgentSession.Holds() && task.Agent != run.Agent ? null : run;
    }

    public Task<List<AgentRunFile>> Files(AgentRun run) => store.RunAsync<List<AgentRunFile>>("agent_run_files", new { run_id = run.Id });

    /// Opens a terminal where the agent goes on. Only for something the person just did here.
    public async Task Resume(AgentRun run)
    {
        if (!Resuming.Add(run.Id)) return;
        Revise();
        try { await store.RunAsync<bool>("agent_resume", new { run_id = run.Id }); }
        finally
        {
            Resuming.Remove(run.Id);
            Revise();
        }
    }

    public void Stop(AgentRun run) => Ask<bool>("stop", new { run_id = run.Id });

    /// Runs the project's checks in the run's folder, which can take minutes.
    public Task RunChecks(AgentRun run, bool byHand) => store.RunAsync<bool>("agent_run_checks", new { run_id = run.Id, by_hand = byHand });

    public Task<AgentReview> Review(AgentRun run) => store.RunAsync<AgentReview>("agent_review", new { run_id = run.Id });

    public Task<List<AgentDiffLine>> Lines(AgentRun run, string path) =>
        store.RunAsync<List<AgentDiffLine>>("agent_review_file", new { run_id = run.Id, path });

    // The person's answers to a review. Only for something they just did here.

    /// Moves the item to Done, after committing what isn't yet when there is a message.
    public Task Accept(AgentRun run, string? message) =>
        store.RunAsync<TaskItem>("agent_accept", new { run_id = run.Id, message = message is null ? null : Plain(message) });

    public Task AskForChanges(AgentRun run, string comment) =>
        store.RunAsync<bool>("agent_ask_for_changes", new { run_id = run.Id, comment = Plain(comment) });

    public Task Discard(AgentRun run) => store.RunAsync<bool>("agent_discard", new { run_id = run.Id });
}
