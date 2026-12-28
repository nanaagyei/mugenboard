using System.Globalization;

namespace OpenBoard.Core;

/// What one person did to one work item.
public sealed record NewsEntry
{
    public string TaskId { get; init; } = "";
    /// "WEB-12", or empty for a deleted item nobody remembers the number of.
    public string Name { get; init; } = "";
    public string Title { get; init; } = "";
    /// "Ben", or "Claude for Ben".
    public string Who { get; init; } = "";
    /// Empty when it isn't known who it was.
    public string MemberId { get; init; } = "";
    /// Goes on after the name: "finished it and changed the notes".
    public string What { get; init; } = "";
    public long At { get; init; }
    /// Whether the item is on the board, to open it.
    public bool IsHere { get; init; }

    public DateTime Time => DateTimeOffset.FromUnixTimeMilliseconds(At).LocalDateTime;
    public string DisplayTitle => Title.Length == 0 ? "A deleted item" : Title;
    public string Line => $"{(Who.Length == 0 ? "Someone" : Who)} {What}";
}

/// What others changed in a project since the person here last looked.
public sealed record News
{
    /// "Ben finished 4 tasks and added 2." Empty when there is nothing new.
    public string Summary { get; init; } = "";
    /// Newest first.
    public List<NewsEntry> Entries { get; init; } = new();
    public long Through { get; init; }
}

/// Part of what everyone did in a project, newest first.
public sealed record Activity
{
    public List<NewsEntry> Entries { get; init; } = new();
    /// Set when there is more before it.
    public long? Before { get; init; }

    /// The entries by day, each day with its name.
    public List<(string Title, List<NewsEntry> Entries)> Days(DateTime now) =>
        Entries.GroupBy(entry => entry.Time.Date).Select(day => (DayTitle(day.Key, now.Date), day.ToList())).ToList();

    public static string DayTitle(DateTime day, DateTime today) =>
        day == today ? "Today" : day == today.AddDays(-1) ? "Yesterday" : day.ToString("D", CultureInfo.CurrentCulture);
}

/// What others changed, and the Activity page. The core finds the words and remembers what was looked at.
public sealed partial class AppModel
{
    /// How many changes the Activity page reads at a time.
    private const int ActivityPart = 200;
    private int activityLimit = ActivityPart;

    public News News { get; private set; } = new();
    public Activity Activity { get; private set; } = new();

    private string? activityPerson;
    /// Whose changes the Activity page shows, by member id. Nothing for everyone's.
    public string? ActivityPerson
    {
        get => activityPerson;
        set
        {
            if (!Set(ref activityPerson, value)) return;
            activityLimit = ActivityPart;
            ReloadActivity();
        }
    }

    /// Activity is for projects with others in them.
    public bool HasActivity(string? projectId) =>
        projectId is not null && (IsShared(ProjectWithId(projectId)) || projectId == destination.ProjectId && News.Entries.Count > 0);

    public List<NewsEntry> NewsOn(string taskId) => News.Entries.Where(entry => entry.TaskId == taskId).ToList();

    private void ReloadNews()
    {
        News = destination.ProjectId is { } id ? Attempt(() => Store.News(id)) ?? new() : new();
        if (isInFront) LookAtSelected();
        ReloadActivity();
    }

    private void ReloadActivity()
    {
        Activity = destination.ProjectId is { } id && projectTab == ProjectTab.Activity
            ? Attempt(() => Store.Activity(id, activityPerson, activityLimit)) ?? new() : new();
        Changed(nameof(Activity));
    }

    /// The item that is open is being looked at, so what changed in it isn't news any more.
    private void LookAtSelected()
    {
        if (selectedTaskId is not { } taskId || destination.ProjectId is not { } id) return;
        var isInInbox = Inbox.Entries.Any(entry => entry.Unread && entry.TaskId == taskId);
        if (!isInInbox && NewsOn(taskId).Count == 0) return;
        Attempt(() => { Store.SeeTask(taskId); });
        if (isInInbox) ReadInbox();
        News = Attempt(() => Store.News(id)) ?? new();
        Changed(nameof(News));
    }

    public void MarkNewsRead()
    {
        if (destination.ProjectId is not { } id || News.Entries.Count == 0) return;
        var through = News.Through;
        Attempt(() => { Store.SeeNews(id, through); });
        ReloadNews();
        Changed(nameof(News));
    }

    public void ShowActivity(Project project)
    {
        if (!HasActivity(project.Id)) return;
        Destination = Destination.Project(project.Id);
        ProjectTab = ProjectTab.Activity;
    }

    public void ShowEarlierActivity()
    {
        activityLimit += ActivityPart;
        ReloadActivity();
    }

    public void Open(NewsEntry entry)
    {
        if (Tasks.FirstOrDefault(task => task.Id == entry.TaskId) is { } task) Open(task);
    }
}
