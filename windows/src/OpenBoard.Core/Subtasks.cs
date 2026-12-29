namespace OpenBoard.Core;

/// Asked before finishing or archiving an item leaves open subtasks behind. `Go` does it and says whether it worked.
public sealed record SubtasksQuestion(TaskItem Task, int Open, bool Archives, Func<bool> Go)
{
    public string Title => $"{(Archives ? "Archive" : "Finish")} “{Task.Title}”?";
    public string Message => Open == 1 ? "It has 1 subtask that isn’t done." : $"It has {Open} subtasks that aren’t done.";
    public string AllButton => $"{(Archives ? "Archive" : "Finish")} {(Open == 1 ? "It" : "Them")} Too";
}

public sealed partial class AppModel
{
    private SubtasksQuestion? subtasksAsking;
    public SubtasksQuestion? SubtasksAsking
    {
        get => subtasksAsking;
        set { if (Set(ref subtasksAsking, value) && value is not null) Opened(Presentation.OpenSubtasks); }
    }

    private List<string> waitingParents = new();

    /// An item whose last subtask was just done, to offer finishing it.
    private TaskItem? partsDone;
    public TaskItem? PartsDone { get => partsDone; set => Set(ref partsDone, value); }

    /// Runs `go`, which finishes or archives an item; with open subtasks below it, asks first what to do with them.
    private bool Closing(TaskItem task, bool archives, Func<bool> go)
    {
        var open = Attempt(() => Store.OpenSubtasks(task.Id))?.Count ?? 0;
        if (open == 0) return go();
        SubtasksAsking = new SubtasksQuestion(task, open, archives, go);
        return false;
    }

    /// Only a move that finishes the item asks.
    private bool Moving(TaskItem? task, Lane lane, Func<bool> go) =>
        task is not null && lane.Status == TaskStatus.Done && task.Status != TaskStatus.Done ? Closing(task, false, go) : go();

    /// `all` finishes or archives the open subtasks too.
    public void AnswerSubtasks(SubtasksQuestion question, bool all)
    {
        SubtasksAsking = null;
        if (!question.Go() || !all) return;
        Attempt(() => Store.CloseSubtasks(question.Task.Id));
        ReloadTasks();
        ReloadPins();
    }

    private void ReloadParents()
    {
        var before = waitingParents;
        try
        {
            waitingParents = Store.WaitingParents();
            if (before.Count > 0 && Store.PartsFinished(before) is [var first, ..]) PartsDone = first;
        }
        catch (CoreException) { }
        // Finished or gone meanwhile, or a subtask is open again.
        if (PartsDone is { } shown && (waitingParents.Contains(shown.Id) || Tasks.FirstOrDefault(task => task.Id == shown.Id) is null or { Status: TaskStatus.Done }))
            PartsDone = null;
    }
}
