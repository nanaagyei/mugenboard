namespace OpenBoard.Core;

/// What a person does with agents from the window: Start with Agent, Review, Resume, and Stop.
public sealed partial class AppModel
{
    public AgentsModel Agents { get; }

    private TaskItem? taskStartingAgent;
    public TaskItem? TaskStartingAgent
    {
        get => taskStartingAgent;
        set { if (Set(ref taskStartingAgent, value) && value is not null) Opened(Presentation.StartAgent); }
    }

    private AgentRun? runBeingReviewed;
    public AgentRun? RunBeingReviewed
    {
        get => runBeingReviewed;
        set { if (Set(ref runBeingReviewed, value) && value is not null) Opened(Presentation.AgentReview); }
    }

    private AgentRun? runBeingStopped;
    public AgentRun? RunBeingStopped
    {
        get => runBeingStopped;
        set { if (Set(ref runBeingStopped, value) && value is not null) Opened(Presentation.StopAgent); }
    }

    /// The Agents page opened an item for its Runs tab; the task panel takes this back.
    public bool IsAskedForRuns { get; set; }

    public void OpenRuns(TaskItem task)
    {
        IsAskedForRuns = true;
        Open(task);
    }

    /// An agent can start on an open item no other agent holds, in a project with a local folder.
    public bool CanStartAgent(TaskItem? task) =>
        task is not null && task.Status != TaskStatus.Done && !task.AgentSession.Holds() && GitHub.ProjectsWithFolder.Contains(task.ProjectId);

    /// The item's run that waits for the person's review.
    public AgentRun? RunToReview(TaskItem? task) =>
        task is not null && Agents.Current(task) is { State: AgentRunState.Review } run ? run : null;

    public async Task ResumeAgent(AgentRun run)
    {
        try { await Agents.Resume(run); }
        catch (CoreException error) { ErrorMessage = error.UserMessage; }
        Reload();
    }

    public void StopAgent(AgentRun run)
    {
        Attempt(() => Agents.Stop(run));
        Reload();
    }

    /// After the person moved an item to In Progress: opens Start with Agent when they turned that on in
    /// Settings. It only asks; nothing starts by itself.
    private void OfferAgent(TaskItem task, TaskStatus? was)
    {
        if (task.Status == TaskStatus.Doing && was != TaskStatus.Doing && Agents.OffersStart && CanStartAgent(task)) _ = Offer();

        async Task Offer()
        {
            // The card is still on its way to its lane.
            await Task.Delay(400);
            if (OpenPresentation is null && !IsDragging) TaskStartingAgent = task;
        }
    }
}
