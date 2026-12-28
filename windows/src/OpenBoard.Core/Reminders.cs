namespace OpenBoard.Core;

/// The notification each morning with what is due and late.
public sealed record ReminderSettings
{
    public bool IsOn { get; init; }
    /// The local time, in minutes after midnight.
    public int Minute { get; init; } = Reminder.Nine;
}

/// When to remind of one work item.
public sealed record TaskReminder
{
    public string TaskId { get; init; } = "";
    /// 0 for the day it is due, 1 for the day before.
    public int DaysBefore { get; init; }
    public int Minute { get; init; } = Reminder.Nine;
}

/// One notification. Without an item it is about several, and opens Home.
public sealed record Reminder
{
    public const int Nine = 9 * 60;
    public string Title { get; init; } = "";
    public string Body { get; init; } = "";
    public string TaskId { get; init; } = "";
    public bool CanPostpone { get; init; }
}

/// Reminders for due dates. The core decides what is due to be told, and tells each once.
public sealed partial class AppModel
{
    /// Something is due.
    public event Action<Reminder>? Reminded;

    /// The window asks once a minute, so also soon after the computer woke up.
    public void TellReminders()
    {
        // The core tells each once, so ask only when there is someone to show it.
        if (Reminded is null) return;
        foreach (var reminder in Attempt(() => Store.RemindersToTell()) ?? new()) Reminded.Invoke(reminder);
    }

    public ReminderSettings ReminderSettings => Attempt(() => Store.ReminderSettings()) ?? new();

    public void SetReminderSettings(ReminderSettings settings) => Attempt(() => { Store.SetReminderSettings(settings); });

    public TaskReminder? ReminderOf(string taskId) => Attempt(() => Store.TaskReminder(taskId));

    /// Null takes the reminder away.
    public void SetReminder(string taskId, TaskReminder? reminder)
    {
        Attempt(() => { if (reminder is null) Store.RemoveTaskReminder(taskId); else Store.SetTaskReminder(reminder with { TaskId = taskId }); });
        ReloadTasks();
    }

    /// What a click on a reminder opens: its item, or Home when it's gone or there are several.
    public void OpenReminder(string taskId)
    {
        if (OpenTask(taskId) is { } task) Open(task);
        else Destination = Destination.Home;
    }

    public void FinishReminded(string taskId)
    {
        if (OpenTask(taskId) is null) return;
        Attempt(() => Store.SetTaskStatus(taskId, TaskStatus.Done));
        ReloadTasks();
    }

    public void Postpone(string taskId)
    {
        if (OpenTask(taskId) is null) return;
        Attempt(() => Store.PostponeTask(taskId));
        ReloadTasks();
    }

    /// The item of a notification, which can be from days ago.
    private TaskItem? OpenTask(string taskId) =>
        taskId.Length == 0 ? null : Projects.SelectMany(project => TasksFor(project.Id)).FirstOrDefault(task => task.Id == taskId);
}
