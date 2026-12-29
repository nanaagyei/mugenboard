namespace OpenBoard.Core;

public enum AgentQueueState { Waiting, Starting, Working, Checking, Review, NeedsYou }

/// One task lined up for an agent. It leaves the queue when the task is done.
public sealed record AgentQueueItem
{
    public string TaskId { get; init; } = "";
    public string Agent { get; init; } = "";
    public AgentQueueState State { get; init; }
    /// What it waits for or what went wrong. May be empty.
    public string Why { get; init; } = "";
    /// What to know about its branch. May be empty.
    public string Warning { get; init; } = "";
    public int Tries { get; init; }
    public long Since { get; init; }

    public bool IsActive => State is AgentQueueState.Starting or AgentQueueState.Working or AgentQueueState.Checking;

    public string Title => State switch
    {
        AgentQueueState.Review => "Ready for review",
        AgentQueueState.NeedsYou => "Needs you",
        _ => State.ToString(),
    };
}

public sealed record AgentQueueLimits
{
    public int AtOnce { get; init; } = 2;
    public int Minutes { get; init; } = 45;
    public int Tries { get; init; } = 1;
}

/// The tasks agents work through, in the person's order. The core decides what runs next.
public sealed record AgentQueue
{
    public bool IsGoing { get; init; }
    /// Why it stands still, when it wasn't the person who paused it.
    public string Paused { get; init; } = "";
    public bool IsServed { get; init; }
    public AgentQueueLimits Limits { get; init; } = new();
    public List<AgentQueueItem> Items { get; init; } = new();

    public int AtWork => Items.Count(item => item.IsActive);

    /// "Going, 2 at work", or why it stands still.
    public string Status
    {
        get
        {
            var working = AtWork == 0 ? "" : $", {AtWork} at work";
            if (!IsGoing) return $"Paused{working}{(Paused.Length == 0 ? "" : $". {Paused}")}";
            return AtWork == 0 && Items.All(item => item.State != AgentQueueState.Waiting) ? "Nothing left to start" : $"Going{working}";
        }
    }

    public string LimitsText
    {
        get
        {
            var tries = Limits.Tries switch
            {
                0 => "no second try when checks fail",
                1 => "one more try when checks fail",
                var more => $"{more} more tries when checks fail",
            };
            return $"Up to {Limits.AtOnce} at once, {Limits.Minutes} minutes each, {tries}.";
        }
    }
}

public sealed partial class AgentsModel
{
    public AgentQueue Queue { get; private set; } = new();
    /// Its agents are being ended.
    public bool IsStoppingQueue { get; private set; }

    /// Whether something new to show was found.
    private bool ReloadQueue()
    {
        AgentQueue found;
        try { found = Ask<AgentQueue>("queue"); }
        catch (CoreException) { return false; }
        if (Json.Same(found, Queue)) return false;
        Queue = found;
        return true;
    }

    /// Works on the queue as long as the window is open, unless another Mugen does. Asked every few seconds.
    public void Serve()
    {
        // One that can't now, in a store that is busy say, asks again.
        try { Ask<bool>("queue_serve"); }
        catch (CoreException) { }
    }

    public AgentQueueItem? Queued(string taskId) => Queue.Items.FirstOrDefault(item => item.TaskId == taskId);

    /// What letting the queue go means for the terminals that open.
    public string QueueNotice() => Ask<string>("queue_notice");

    /// The open tasks of a module that can be added, in the order of its board.
    public List<string> QueueCandidates(string moduleId) => Ask<List<string>>("queue_candidates", new { module_id = moduleId });

    // Only for something the person just did here. All throw when the core refuses.

    /// Adds all of them or none.
    public void AddToQueue(IEnumerable<string> taskIds, string agent) => ChangeQueue("queue_add", new { task_ids = taskIds, agent });
    public void RemoveFromQueue(string taskId) => ChangeQueue("queue_remove", new { task_id = taskId });
    public void MoveInQueue(string taskId, int index) => ChangeQueue("queue_move", new { task_id = taskId, index });
    public void LetQueueGo() => ChangeQueue("queue_go");
    public void PauseQueue() => ChangeQueue("queue_pause");
    public void SetQueueLimits(AgentQueueLimits limits) => ChangeQueue("queue_limits", new { limits });

    private void ChangeQueue(string operation, object? args = null)
    {
        Ask<bool>(operation, args);
        if (ReloadQueue()) Revise();
    }

    /// Pauses the queue and ends its agents at work with everything they started.
    public async Task StopQueue()
    {
        if (IsStoppingQueue) return;
        IsStoppingQueue = true;
        Revise();
        try { await store.RunAsync<bool>("agent_queue_stop_all"); }
        finally
        {
            IsStoppingQueue = false;
            ReloadQueue();
            Revise();
        }
    }
}
