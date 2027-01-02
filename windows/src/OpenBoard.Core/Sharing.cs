namespace OpenBoard.Core;

public enum SharingState
{
    UpToDate,
    /// Changes wait to be sent, or it wasn't checked yet.
    Waiting,
    Offline,
    /// Something only a person can put right; the line says what.
    Attention,
    /// Asked to join, or let in and the project is on its way.
    Joining,
}

/// A project that is shared from this computer, or that it asked to join.
public sealed record SharedProject
{
    public string Number { get; init; } = "";
    /// Nothing until it has arrived.
    public string? ProjectId { get; init; }
    /// What the invitation said, while the project isn't here. Can be empty.
    public string Name { get; init; } = "";
    public string From { get; init; } = "";
    /// To tell whoever invited, while they haven't let this computer in.
    public string Code { get; init; } = "";
    public SharingState State { get; init; }
    /// How it is doing, in one line, with what to do when there is something.
    public string Line { get; init; } = "";
    /// Changes made here that the others don't have.
    public int Waiting { get; init; }
    /// Everyone who is in with a computer of their own, by member id.
    public List<string> People { get; init; } = new();
    /// This computer is no longer in: it left, or was removed.
    public bool IsOut { get; init; }
    /// The person here can invite and remove others.
    public bool IsOwner { get; init; }
    /// How many ask to join.
    public int Asking { get; init; }

    public string DisplayName => Name.Length == 0 ? "A shared project" : Name;
    public string Inviter => From.Length == 0 ? "Someone" : From;

    /// A few words for how it is doing, where there is no room for its line. Empty when all is well.
    public string Words => (Asking, State, Waiting) switch
    {
        (1, _, _) => "1 asks to join",
        ( > 1, _, _) => $"{Asking} ask to join",
        (_, SharingState.Waiting, 1) => "1 change waiting",
        (_, SharingState.Waiting, > 1) => $"{Waiting} changes waiting",
        (_, SharingState.Offline, _) => "Offline",
        (_, SharingState.Attention, _) => "Needs attention",
        _ => "",
    };
}

public sealed record SharingPerson
{
    /// Their member id in the project.
    public string Id { get; init; } = "";
    public bool IsMe { get; init; }
    public bool IsOwner { get; init; }
    public int Computers { get; init; }

    /// "Owner, 2 computers", beside someone's name.
    public string Standing => (IsOwner, Computers > 1) switch
    {
        (true, false) => "Owner",
        (true, true) => $"Owner, {Computers} computers",
        (false, false) => "Joined",
        (false, true) => $"{Computers} computers",
    };
}

public sealed record SharingInvitation
{
    public string Id { get; init; } = "";
    /// Whose computer it is for, by member id; nothing for someone new.
    public string? Person { get; init; }
    /// "Ends in 6 days."
    public string Ends { get; init; } = "";
}

public sealed record SharingPeople
{
    public List<SharingPerson> People { get; init; } = new();
    public List<SharingInvitation> Invitations { get; init; } = new();
}

/// Someone who asks to join.
public sealed record SharingRequest
{
    /// Can be empty when this computer can't read it.
    public string Name { get; init; } = "";
    /// The same on their screen, unless someone is in between.
    public string Code { get; init; } = "";
    /// Another computer of this member.
    public string? Person { get; init; }
    /// Two computers ask with one invitation: someone else has the link.
    public bool Contested { get; init; }
    public bool Expired { get; init; }

    public string DisplayName => Name.Length == 0 ? "Someone" : Name;
    /// Whether it can be answered, or needs a new invitation.
    public bool CanLetIn => !Contested && !Expired;

    public string Line =>
        Contested ? "Two computers ask with one invitation, so someone else has the link. Cancel it and send a new one."
        : Expired ? $"{DisplayName} asks to join, but the invitation has ended. Send a new one."
        : $"{DisplayName} asks to join. Compare the code first.";
}

/// Where a shared project is stored. A relay needs nobody to be given access; a repository does.
public sealed record SharingPlace
{
    public string Address { get; init; } = "";
    public bool IsRelay { get; init; }
}

/// What an invitation says it is, before anything is asked.
public sealed record SharingLink
{
    /// Both can be empty.
    public string Project { get; init; } = "";
    public string From { get; init; } = "";
    /// The repository or relay.
    public string Address { get; init; } = "";
}

/// Something two people changed at the same time.
public sealed record SharingClash
{
    /// As in History.
    public string Field { get; init; } = "";
    public string Who { get; init; } = "";
    public string Mine { get; init; } = "";
    public string Theirs { get; init; } = "";
    /// Mine is on the board. Otherwise theirs is.
    public bool MineCounts { get; init; }
}

/// What a person is asked before leaving, which depends on who else is there.
public sealed record LeaveQuestion
{
    public string Title { get; init; } = "";
    public string Detail { get; init; } = "";
    /// The button that keeps the project here, and the one that takes it off this computer. Neither when
    /// it can't be left yet.
    public string? Keep { get; init; }
    public string? Remove { get; init; }
    /// The others aren't told: this computer is out already, or they can't be reached.
    public bool OnlyHere { get; init; }

    public static LeaveQuestion Of(string project, SharingPeople people, bool isOut, bool isOnRelay = false)
    {
        var others = people.People.Where(person => !person.IsMe).ToList();
        if (isOut)
        {
            return new()
            {
                Title = $"Stop Sharing {project}?",
                Detail = "You’re no longer in this project, so nothing new arrives. Keep what’s here as a project of your own, or remove it from this computer.",
                Keep = "Keep a Copy", Remove = "Remove from This Computer", OnlyHere = true,
            };
        }
        if (others.Count == 0)
        {
            return new()
            {
                Title = $"Stop Sharing {project}?",
                Detail = "Nobody else is in it. The project stays on this computer as your own, and "
                    + (isOnRelay ? "is removed from the relay." : "what’s in the repository stays there until you delete it."),
                Keep = "Stop Sharing",
            };
        }
        if (people.People.Any(person => person is { IsMe: true, IsOwner: true }) && !others.Any(person => person.IsOwner))
            return new() { Title = "You Are the Only Owner", Detail = "Make someone else an owner under People first, so they can go on." };
        return new()
        {
            Title = $"Leave {project}?",
            Detail = "The others hear that you left, and nothing new arrives here. Keep a private copy, or remove the project from this computer. Coming back takes a new invitation.",
            Keep = "Leave and Keep a Copy", Remove = "Leave and Remove",
        };
    }

    /// Asked when telling the others failed.
    public static LeaveQuestion CouldNotTell(string problem) => new()
    {
        Title = "The Others Couldn’t Be Told",
        Detail = $"{problem}\n\nYou can stop sharing on this computer only. The others still see you as part of the project.",
        Keep = "Stop Here and Keep a Copy", Remove = "Stop Here and Remove", OnlyHere = true,
    };
}

/// A dialog about sharing. One is open at a time (`AppModel.SharingSheet`).
/// How a team comes to work on one board, in the core's words. Steps count on from part to part.
public sealed record SharingGuide
{
    public string About { get; init; } = "";
    public List<SharingGuidePart> Parts { get; init; } = new();
    public List<string> Notes { get; init; } = new();
}

public sealed record SharingGuidePart
{
    public string Title { get; init; } = "";
    public int First { get; init; }
    public List<string> Steps { get; init; } = new();
}

public abstract record SharingSheet
{
    /// Who is in the project, shared or not.
    public sealed record People(Project Project) : SharingSheet;
    public sealed record Share(Project Project) : SharingSheet;
    public sealed record Invite(Project Project, bool ForMe) : SharingSheet;
    public sealed record LetIn(Project Project, SharingRequest Request) : SharingSheet;
    /// Joining from this link, or by pasting one when it's empty.
    public sealed record Join(string Link) : SharingSheet;
    /// A project this computer asked to join, by its number.
    public sealed record Joining(string Number) : SharingSheet;
    public sealed record Leave(Project Project) : SharingSheet;
    public sealed record Both(TaskItem Task, SharingClash Clash) : SharingSheet;
    public sealed record Guide : SharingSheet;

    /// The same while it's about the same thing, so a reload doesn't open it anew.
    public string Key => this switch
    {
        People one => $"people-{one.Project.Id}",
        Share one => $"share-{one.Project.Id}",
        Invite one => $"invite-{one.Project.Id}-{one.ForMe}",
        LetIn one => $"let-in-{one.Project.Id}-{one.Request.Code}",
        Join one => $"join-{one.Link}",
        Joining one => $"joining-{one.Number}",
        Leave one => $"leave-{one.Project.Id}",
        Both one => $"both-{one.Task.Id}-{one.Clash.Field}",
        Guide => "guide",
        _ => "",
    };
}

/// Shared projects as the window shows them. The rules live in the core, which also syncs them by itself
/// once `Start` was called. What runs Git or reads the password store goes through `ProjectStore.RunAsync`.
public sealed class SharingModel
{
    private readonly ProjectStore store;
    private long asked;

    public SharingModel(ProjectStore store) => this.store = store;

    /// Every shared project, and those this computer asked to join.
    public IReadOnlyList<SharedProject> Projects { get; private set; } = Array.Empty<SharedProject>();
    /// What is on its way to the others, by project.
    public Dictionary<string, string> Working { get; } = new(StringComparer.Ordinal);
    /// Something changed that the store doesn't know: who asks to join, or what is being sent.
    public event Action? Changed;

    private T Ask<T>(string operation, object? args = null) => store.Sharing<T>(operation, args);

    /// Nothing when there is nothing, or it can't be read just now.
    private T? AskQuietly<T>(string operation, object? args) where T : class
    {
        try
        {
            var found = Ask<System.Text.Json.JsonElement>(operation, args);
            // An answer of nothing at all comes as Undefined.
            return found.ValueKind is System.Text.Json.JsonValueKind.Null or System.Text.Json.JsonValueKind.Undefined
                ? null : Json.Read<T>(found.GetRawText());
        }
        catch (CoreException) { return null; }
    }
    private Task Tell(string operation, object args) => store.RunAsync<bool>("share_" + operation, args);

    /// Has to show wherever people share.
    public string Warning => Ask<string>("warning");

    public SharingGuide Guide => Ask<SharingGuide>("guide");

    /// Syncs shared projects by itself from now on, until the store closes.
    public void Start() => Ask<bool>("start_syncing");

    public void Reload()
    {
        try
        {
            asked = Ask<long>("generation");
            Projects = Ask<List<SharedProject>>("projects");
        }
        catch (CoreException) { }
    }

    /// Whether someone asked to join, or no longer does, since the last look. Cheap: once a second.
    public void Poll()
    {
        try { if (Ask<long>("generation") == asked) return; }
        catch (CoreException) { return; }
        Reload();
        Changed?.Invoke();
    }

    public void Say(string projectId, string? working)
    {
        if (working is null) Working.Remove(projectId);
        else Working[projectId] = working;
        Changed?.Invoke();
    }

    public SharedProject? Of(string? projectId) => projectId is null ? null : Projects.FirstOrDefault(one => one.ProjectId == projectId);
    /// Asked for, and not here yet.
    public IEnumerable<SharedProject> Joining => Projects.Where(one => one.ProjectId is null);

    // Quick ones.

    public SharingPeople? People(string projectId) => AskQuietly<SharingPeople>("people", new { project_id = projectId });
    public List<SharingRequest> Requests(string projectId) => AskQuietly<List<SharingRequest>>("requests", new { project_id = projectId }) ?? new();
    public bool IsOnRelay(string projectId) => AskQuietly<SharingPlace>("place", new { project_id = projectId })?.IsRelay ?? false;
    public string WhatIsShared(string projectId) => Ask<string>("what_is_shared", new { project_id = projectId });
    public List<SharingClash> Clashes(string taskId) => AskQuietly<List<SharingClash>>("clashes", new { task_id = taskId }) ?? new();
    public void SettleClash(string taskId, string field, bool swap) => Ask<bool>("settle_clash", new { task_id = taskId, field, swap });
    /// What a link is for. Nothing is asked of the network, and nobody joins. Throws when it isn't one.
    public SharingLink ReadLink(string link) => Ask<SharingLink>("read_link", new { link });

    // These take their time.

    /// Whether a project can be shared through this repository.
    public Task Check(string address) => Tell("check", new { address });
    public Task Share(string projectId, string address) => Tell("share", new { project_id = projectId, address });
    /// The same through a relay, with its password for new projects, which isn't kept.
    public Task CheckRelay(string address, string password) => Tell("check_relay", new { address, password });
    public Task ShareRelay(string projectId, string address, string password) => Tell("share_relay", new { project_id = projectId, address, password });
    /// A link for one person, or for another computer of the person here.
    public Task<string> Invite(string projectId, bool forMe) => store.RunAsync<string>("share_invite", new { project_id = projectId, for_me = forMe });
    public Task CancelInvitation(string projectId, string invitation) => Tell("cancel_invitation", new { project_id = projectId, invitation });
    /// Asks to join. Returns the code to tell whoever invited.
    public Task<string> Join(string link) => store.RunAsync<string>("share_join", new { link });
    /// Syncs, and looks who asks to join.
    public Task<List<SharingRequest>> Look(string projectId) => store.RunAsync<List<SharingRequest>>("share_look", new { project_id = projectId });
    /// `member` says who they are, when they were on the board by name.
    public Task LetIn(string projectId, string code, string? member) => Tell("let_in", new { project_id = projectId, code, member });
    public Task Remove(string projectId, string person) => Tell("remove", new { project_id = projectId, person });
    public Task SetOwner(string projectId, string person, bool owner) => Tell("set_owner", new { project_id = projectId, person, owner });
    public Task Sync(string number) => Tell("sync", new { number });
    /// Leaves; the others hear of it. `onlyHere` doesn't tell them, for when that can't be done.
    public Task Leave(string projectId, bool delete, bool onlyHere) =>
        Tell(onlyHere ? "stop_here" : "leave", new { project_id = projectId, delete });
    public Task ForgetRequest(string number) => Tell("forget_request", new { number });
}

/// What a person does with a shared project from the window.
public sealed partial class AppModel
{
    public SharingModel Sharing { get; }

    private SharingSheet? sharingSheet;
    public SharingSheet? SharingSheet
    {
        get => sharingSheet;
        set
        {
            // Asking to join is a start too, and the way back to the code is in the sidebar, which the welcome hides.
            if (value is SharingSheet.Joining && IsShowingWelcome) SkipWelcome();
            if (Set(ref sharingSheet, value) && value is not null) Opened(Presentation.Sharing);
        }
    }

    public bool IsShared(Project? project) => Sharing.Of(project?.Id) is not null;

    /// Share Project…, or who is in it once it's shared.
    public void ShowSharing(Project project) =>
        SharingSheet = IsShared(project) ? new SharingSheet.People(project) : new SharingSheet.Share(project);

    private string? waitingLink;

    /// Only shows what the invitation is for: joining takes a click there. False when it's no link of ours.
    public bool OpenLink(string link)
    {
        if (!LinkDoor.IsLink(link)) return false;
        waitingLink = link;
        OfferLink();
        return true;
    }

    /// Shows a link that was opened. It waits while a dialog is open, which may hold unsaved text.
    public void OfferLink()
    {
        if (waitingLink is not { } link || OpenPresentation is not (null or Presentation.Search)) return;
        waitingLink = null;
        SharingSheet = new SharingSheet.Join(link);
    }

    public bool CanInvite(Project? project) => Sharing.Of(project?.Id) is { IsOwner: true, IsOut: false };

    public bool CanSyncShared(Project? project) =>
        Sharing.Of(project?.Id) is { IsOut: false } && !Sharing.Working.ContainsKey(project!.Id);

    public async Task SyncShared(Project project)
    {
        if (Sharing.Of(project.Id) is not { } shared) return;
        if (await TellOthers(project.Id, "Syncing…", () => Sharing.Sync(shared.Number)) is { } problem) ErrorMessage = problem;
    }

    /// Something the others have to hear of. `said` shows meanwhile. Returns what went wrong, or nothing.
    public async Task<string?> TellOthers(string projectId, string said, Func<Task> work)
    {
        if (Sharing.Working.ContainsKey(projectId)) return "Something else is on its way. Try again in a moment.";
        Sharing.Say(projectId, said);
        try
        {
            await work();
            return null;
        }
        catch (CoreException error)
        {
            return error.UserMessage;
        }
        finally
        {
            Reload();
            Sharing.Say(projectId, null);
        }
    }

    /// What two people changed on this item at the same time, until someone here looked at both.
    public List<SharingClash> ClashesOf(TaskItem? task) =>
        task is not null && Sharing.Of(task.ProjectId) is not null ? Sharing.Clashes(task.Id) : new();

    public void Settle(SharingClash clash, TaskItem task, bool swap)
    {
        Attempt(() => Sharing.SettleClash(task.Id, clash.Field, swap));
        Reload();
    }

    /// Asks before deleting a project. A shared one is left instead, so the others hear of it.
    public void RequestDelete(Project project)
    {
        if (IsShared(project)) SharingSheet = new SharingSheet.Leave(project);
        else ProjectPendingDeletion = project;
    }
}
