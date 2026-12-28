using System.Globalization;

namespace OpenBoard.Core;

/// The person at this computer, as the others see them. An empty name means it isn't set.
public sealed record Profile
{
    public string Name { get; init; } = "";
    /// Empty color and icon: the app picks a color and shows initials.
    public string Color { get; init; } = "";
    public string Icon { get; init; } = "";
}

public enum MemberState { Active, Removed }

/// Someone in a project. A removed person keeps their row, since History names them.
public sealed record Member
{
    public string Id { get; init; } = "";
    public string ProjectId { get; init; } = "";
    public string Name { get; init; } = "";
    public string Color { get; init; } = "";
    public string Icon { get; init; } = "";
    public MemberState State { get; init; }
    public long CreatedAt { get; init; }
    /// The person at this computer.
    public bool IsMe { get; init; }

    /// What stands for someone without a picture: "AM" for Ama Mensah, "A" for Ama.
    public string Initials => InitialsOf(Name);

    public static string InitialsOf(string name)
    {
        var words = name.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
        var ends = words.Length > 1 ? new[] { words[0], words[^1] } : words;
        return string.Concat(ends.Select(word => char.IsSurrogatePair(word, 0) ? word[..2] : word[..1])).ToUpper(CultureInfo.InvariantCulture);
    }
}

/// Who is in a project, who a work item is assigned to, and the person at this computer.
public sealed partial class AppModel
{
    public Profile Profile { get; private set; } = new();
    public IReadOnlyList<Member> People { get; private set; } = Array.Empty<Member>();

    private TaskItem? taskWaitingForName;
    /// The item to assign to the person here, once they said what they are called.
    public TaskItem? TaskWaitingForName
    {
        get => taskWaitingForName;
        set { if (Set(ref taskWaitingForName, value) && value is not null) Opened(Presentation.AskName); }
    }

    private void ReloadPeople()
    {
        Profile = Attempt(() => Store.Profile()) ?? new Profile();
        People = Attempt(() => Store.Members(null)) ?? new List<Member>();
    }

    /// Everyone still in a project. The person at this computer comes with their own name and picture.
    public List<Member> PeopleIn(string projectId) =>
        People.Where(member => member.ProjectId == projectId && member.State == MemberState.Active).ToList();

    public Member? AssigneeOf(TaskItem task) =>
        task.AssigneeId is { } id ? People.FirstOrDefault(member => member.Id == id) : null;

    /// Whether a project has anyone to tell apart. One person's board shows nothing about people.
    public bool ShowsPeople(string projectId) =>
        PeopleIn(projectId).Count > 1 || TasksFor(projectId).Any(task => task.AssigneeId is not null);

    public bool IsMine(TaskItem task) => AssigneeOf(task) is { IsMe: true };

    public void Assign(TaskItem task, string? memberId)
    {
        if (task.AssigneeId == memberId) return;
        Attempt(() => { Store.SetAssignee(task.Id, memberId); });
        ReloadTasks();
    }

    private HashSet<string> personFilter = new();
    /// Member ids; the empty one stands for items that are nobody's.
    public HashSet<string> PersonFilter { get => personFilter; set { personFilter = value; FiltersChanged(); } }

    /// Who a new item goes to while the board shows one person's items.
    private string? FilteredAssignee(string projectId) =>
        PersonFilter.Count == 1 ? PeopleIn(projectId).FirstOrDefault(member => PersonFilter.Contains(member.Id))?.Id : null;

    /// Open items of the person here in every project, what they work on first.
    public List<TaskItem> MyTasks() =>
        Tasks.Any(IsMine) ? Attempt(() => Store.MyTasks()) ?? new List<TaskItem>() : new List<TaskItem>();

    /// Asks for their name first when it isn't set yet.
    public void AssignToMe(TaskItem task)
    {
        if (Profile.Name.Length == 0)
        {
            TaskWaitingForName = task;
            return;
        }
        Attempt(() => { Store.AssignToMe(task.Id); });
        ReloadTasks();
    }

    /// Saves the name the others see. Returns what is wrong with it, or nothing once it's saved.
    public string? ProblemSavingName(string name)
    {
        name = name.Trim();
        return name.Length == 0 ? "Enter your name first." : ProblemSaving(Profile with { Name = name });
    }

    public string? ProblemSaving(Profile profile)
    {
        if (profile == Profile) return null;
        try { Store.SetProfile(profile); }
        catch (CoreException error) { return error.UserMessage; }
        ReloadTasks();
        return null;
    }

    /// Someone who works on the project without a computer of their own in it, so items can be theirs.
    public string? ProblemAddingPerson(string projectId, string name)
    {
        try { Store.AddMember(projectId, name); }
        catch (CoreException error) { return error.UserMessage; }
        ReloadTasks();
        return null;
    }

    public void UpdatePerson(Member member) => ChangePeople(() => Store.UpdateMember(member));

    /// Their name stays in History; their open work items become unassigned.
    public void RemovePerson(Member member) => ChangePeople(() => Store.RemoveMember(member.Id));
    public void ReturnPerson(Member member) => ChangePeople(() => Store.ReturnMember(member.Id));
    public void SetThisIsMe(Member member) => ChangePeople(() => Store.SetMe(member.Id));

    private void ChangePeople(Func<Member> change)
    {
        Attempt(() => { change(); });
        ReloadTasks();
    }
}
