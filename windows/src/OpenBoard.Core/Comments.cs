namespace OpenBoard.Core;

/// What someone wrote below a work item.
public sealed record Comment
{
    public string Id { get; init; } = "";
    public string TaskId { get; init; } = "";
    public string MemberId { get; init; } = "";
    /// "Ben", or "Claude for Ben".
    public string Who { get; init; } = "";
    /// Markdown, with people as "@Ben".
    public string Text { get; init; } = "";
    /// The "@Ben"s in it that mean someone.
    public List<string> Mentions { get; init; } = new();
    public long CreatedAt { get; init; }
    public long? EditedAt { get; init; }
    public bool IsMine { get; init; }

    public DateTime Time => DateTimeOffset.FromUnixTimeMilliseconds(CreatedAt).LocalDateTime;
}

/// Who can be meant by the "@" someone is typing.
public sealed record MentionChoices
{
    /// The end of the text, which the chosen "@Ben " takes the place of.
    public string Typed { get; init; } = "";
    public List<Member> People { get; init; } = new();
}

public enum InboxReason { Mention, Comment, Answer, Assigned }

/// Something others did that is for the person here.
public sealed record InboxEntry
{
    public long Id { get; init; }
    public InboxReason Reason { get; init; }
    /// Goes on after the name: "mentioned you".
    public string What { get; init; } = "";
    public string Who { get; init; } = "";
    public string MemberId { get; init; } = "";
    public string ProjectId { get; init; } = "";
    public string TaskId { get; init; } = "";
    /// "WEB-12".
    public string Name { get; init; } = "";
    public string Title { get; init; } = "";
    public string Text { get; init; } = "";
    /// The start of the comment on one line, without Markdown marks. Empty for an assignment.
    public string Short { get; init; } = "";
    public string CommentId { get; init; } = "";
    public long At { get; init; }
    public bool Unread { get; init; }

    public DateTime Time => DateTimeOffset.FromUnixTimeMilliseconds(At).LocalDateTime;
    public string Line => $"{Who} {What}";
    public string About => $"{Name} {Title}";
}

public sealed record Inbox
{
    /// Newest first: what is unread, and what was read in the last month.
    public List<InboxEntry> Entries { get; init; } = new();
    public int Unread { get; init; }
    /// What arrives after this was read stays unread.
    public long Through { get; init; }
}

/// One notification. Without an item it opens the Inbox.
public sealed record InboxNotice(string Title, string Body, string TaskId)
{
    /// More than this many at once are told as a number.
    private const int Most = 3;

    public static List<InboxNotice> For(IReadOnlyList<InboxEntry> entries)
    {
        if (entries.Count > Most)
            return new() { new($"{entries.Count} new in your Inbox", $"From {string.Join(", ", entries.Select(entry => entry.Who).Distinct().Order())}", "") };
        return entries.Select(entry =>
            new InboxNotice(entry.Line, entry.Short.Length == 0 ? entry.About : $"{entry.About}\n{entry.Short}", entry.TaskId)).ToList();
    }
}

/// Comments, and the Inbox. The core decides what is in it, and remembers what was read and told.
public sealed partial class AppModel
{
    public Inbox Inbox { get; private set; } = new();

    /// Whether the person has the window in front of them. What arrives about the open item is only
    /// read then, and only otherwise worth a notification.
    private bool isInFront = true;
    public bool IsInFront
    {
        get => isInFront;
        set
        {
            if (isInFront == value) return;
            isInFront = value;
            if (value) LookAtSelected();
        }
    }

    /// Something arrived while the person is elsewhere.
    public event Action<InboxNotice>? Told;

    /// Only shared projects have others who write.
    public bool HasInbox => Sharing.Projects.Count > 0 || Inbox.Entries.Count > 0;

    /// The task panel takes this back once it has shown the comments.
    public bool IsAskedForComments { get; set; }

    private void ReloadInbox()
    {
        var arrived = Attempt(() => Store.InboxToTell()) ?? new();
        if (!isInFront && arrived.Count > 0 && Settings.Bool(SettingKey.NotifiesInbox))
            foreach (var notice in InboxNotice.For(arrived)) Told?.Invoke(notice);
        ReadInbox();
    }

    private void ReadInbox()
    {
        Inbox = Attempt(() => Store.Inbox()) ?? new();
        Changed(nameof(Inbox));
    }

    public void ShowInbox()
    {
        if (HasInbox) Destination = Destination.Inbox;
    }

    public void MarkInboxRead()
    {
        if (Inbox.Unread == 0) return;
        var through = Inbox.Through;
        Attempt(() => { Store.SeeInbox(through); });
        ReadInbox();
    }

    public void Open(InboxEntry entry)
    {
        Attempt(() => { Store.SeeInboxEntry(entry.Id); });
        ReadInbox();
        OpenItem(entry);
    }

    /// What a click on a notification opens: its item, or the Inbox.
    public void OpenNotice(string taskId)
    {
        if (Inbox.Entries.FirstOrDefault(entry => entry.TaskId == taskId) is not { } entry || !OpenItem(entry)) ShowInbox();
    }

    private bool OpenItem(InboxEntry entry)
    {
        if (ProjectWithId(entry.ProjectId) is null || TasksFor(entry.ProjectId).FirstOrDefault(task => task.Id == entry.TaskId) is not { } task) return false;
        IsAskedForComments = entry.Reason != InboxReason.Assigned;
        Open(task);
        return true;
    }

    public List<Comment> Comments(string taskId) => Attempt(() => Store.Comments(taskId)) ?? new();

    /// Who to suggest for the comment up to the caret.
    public MentionChoices MentionChoices(string projectId, string before) =>
        Attempt(() => Store.MentionChoices(projectId, before)) ?? new();

    /// Adds a comment, or saves the one that is being edited.
    public bool SendComment(string taskId, string? editing, string text)
    {
        var sent = Attempt(() => editing is null ? Store.AddComment(taskId, text) : Store.EditComment(editing, text));
        if (sent is not null) ReloadTasks();
        return sent is not null;
    }

    public void DeleteComment(Comment comment)
    {
        Attempt(() => { Store.DeleteComment(comment.Id); });
        ReloadTasks();
    }
}
