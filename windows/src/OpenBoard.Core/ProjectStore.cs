using System.Text.Json;

namespace OpenBoard.Core;

public enum CoreErrorKind { Storage, NotFound, InvalidInput, Import, BadCall }

public sealed class CoreException : Exception
{
    public CoreException(CoreErrorKind kind, string message) : base(message) => Kind = kind;

    public CoreErrorKind Kind { get; }

    public string UserMessage => Kind == CoreErrorKind.NotFound ? "That item no longer exists." : Message;
}

public sealed partial class ProjectStore : IDisposable
{
    public const string InMemory = ":memory:";

    private readonly Native.StoreHandle handle;

    private ProjectStore(Native.StoreHandle handle) => this.handle = handle;

    public static ProjectStore Open(string path) => new(Native.Open(path));

    public static string DefaultPath() => Native.DefaultStorePath();

    public string CheckProjectKey(string key) =>
        Call<string>("check_project_key", new System.Text.Json.Nodes.JsonObject { ["key"] = key });

    public static string AgentGuide() => Native.Guide();

    /// A call on the connector hub.
    public T Hub<T>(string operation, object? args = null) => Call<T>("hub_" + operation, args);

    /// A quick call on the GitHub hub; the ones that reach GitHub or run Git go through `RunAsync`.
    public T GitHub<T>(string operation, object? args = null) => Call<T>("github_" + operation, args);

    /// A quick call on the agent hub; the ones that start programs or ask Git go through `RunAsync`.
    public T Agents<T>(string operation, object? args = null) => Call<T>("agent_" + operation, args);

    /// A quick call on the sharing hub; the ones that run Git go through `RunAsync`.
    public T Sharing<T>(string operation, object? args = null) => Call<T>("share_" + operation, args);

    public Profile Profile() => Call<Profile>("profile", null);
    public Profile SetProfile(Profile profile) => Call<Profile>("set_profile", new { profile });
    public List<Member> Members(string? projectId) => Call<List<Member>>("members", new { project_id = projectId });
    public Member AddMember(string projectId, string name) => Call<Member>("add_member", new { project_id = projectId, name });
    public Member UpdateMember(Member member) => Call<Member>("update_member", new { member });
    public Member RemoveMember(string id) => Call<Member>("remove_member", new { id });
    public Member ReturnMember(string id) => Call<Member>("return_member", new { id });
    public Member SetMe(string memberId) => Call<Member>("set_me", new { member_id = memberId });
    public TaskItem SetAssignee(string taskId, string? memberId) => Call<TaskItem>("set_assignee", new { task_id = taskId, member_id = memberId });
    public List<TaskItem> MyTasks() => Call<List<TaskItem>>("my_tasks", null);
    public TaskItem AssignToMe(string taskId) => Call<TaskItem>("assign_to_me", new { task_id = taskId });

    public News News(string projectId) => Call<News>("news", new { project_id = projectId });
    public bool SeeNews(string projectId, long through) => Call<bool>("see_news", new { project_id = projectId, through });
    public bool SeeTask(string taskId) => Call<bool>("see_task", new { task_id = taskId });
    public Activity Activity(string projectId, string? memberId, int limit) =>
        Call<Activity>("activity", new { project_id = projectId, member_id = memberId, limit });

    public List<Comment> Comments(string taskId) => Call<List<Comment>>("comments", new { task_id = taskId });
    public Comment AddComment(string taskId, string text) => Call<Comment>("add_comment", new { task_id = taskId, text });
    public Comment EditComment(string id, string text) => Call<Comment>("edit_comment", new { id, text });
    public bool DeleteComment(string id) => Call<bool>("delete_comment", new { id });
    public MentionChoices MentionChoices(string projectId, string before) =>
        Call<MentionChoices>("mention_choices", new { project_id = projectId, before });
    public Inbox Inbox() => Call<Inbox>("inbox", null);
    public List<InboxEntry> InboxToTell() => Call<List<InboxEntry>>("inbox_to_tell", null);
    public bool SeeInbox(long through) => Call<bool>("see_inbox", new { through });
    public bool SeeInboxEntry(long id) => Call<bool>("see_inbox_entry", new { id });

    public List<string> FilterTasks(string? projectId, TaskFilter filter) => Call<List<string>>("filter_tasks", new { project_id = projectId, filter });
    public List<SavedView> Views(string? projectId) => Call<List<SavedView>>("views", new { project_id = projectId });
    public List<TaskItem> ViewTasks(string id) => Call<List<TaskItem>>("view_tasks", new { id });
    public SavedView SaveView(SavedView view) => Call<SavedView>("save_view", new { view });
    public bool DeleteView(string id) => Call<bool>("delete_view", new { id });
    public bool MoveView(string id, int index) => Call<bool>("move_view", new { id, index });

    /// `literal` are the UTF-8 offsets of words that stay in the title.
    public QuickDraft QuickRead(string line, int[] literal) => Call<QuickDraft>("quick_read", new { line, literal });
    public void QuickAdd(string line, string day, int[] literal, bool top) => Run("quick_add", new { line, day, literal, top });

    public UpdateState UpdateState() => Call<UpdateState>("update_state", null);
    public bool AllowUpdateChecks(bool allowed) => Call<bool>("allow_update_checks", new { allowed });
    public bool UpdateCheckIsDue() => Call<bool>("update_check_is_due", null);
    public bool HideUpdate(string version) => Call<bool>("hide_update", new { version });
    public ReminderSettings ReminderSettings() => Call<ReminderSettings>("reminder_settings", null);
    public bool SetReminderSettings(ReminderSettings settings) => Call<bool>("set_reminder_settings", new { settings });
    public TaskReminder? TaskReminder(string taskId) => CallOptional<TaskReminder>("task_reminder", new { task_id = taskId });
    public bool SetTaskReminder(TaskReminder reminder) => Call<bool>("set_task_reminder", new { reminder });
    public bool RemoveTaskReminder(string taskId) => Call<bool>("remove_task_reminder", new { task_id = taskId });
    public List<Reminder> RemindersToTell() => Call<List<Reminder>>("reminders_to_tell", null);
    public AgentUsage AgentUsage() => Call<AgentUsage>("ai_usage", null);
    public void SetAgentUsageLimits(UsageLimits limits) => Call<bool>("ai_usage_limits", new { limits });
    public List<string> AgentUsageToTell() => Call<List<string>>("ai_usage_to_tell", null);
    public TaskItem PostponeTask(string id) => Call<TaskItem>("postpone_task", new { id });

    private sealed record JobState
    {
        public bool Done { get; init; }
        public string Status { get; init; } = "";
        public double? Progress { get; init; }
        public JsonElement Answer { get; init; }
    }

    private static readonly TimeSpan JobPause = TimeSpan.FromMilliseconds(100);

    /// Runs any call that can take a while on a thread of the core's, and asks how it's going until
    /// it's done, so whoever awaits it never blocks. `going` gets the newest status line and progress
    /// (0 to 1) each time. Cancelling asks the call to stop; its answer, or its error, still comes back.
    public async Task<T> RunAsync<T>(string method, object? args = null, Action<string, double?>? going = null,
        CancellationToken cancel = default)
    {
        var job = Call<ulong>("job_start", new { method, args });
        var cancelled = false;
        while (true)
        {
            if (cancel.IsCancellationRequested && !cancelled)
            {
                cancelled = true;
                Run("job_cancel", new { job });
            }
            var state = Call<JobState>("job_state", new { job });
            if (state.Done)
            {
                var answer = System.Text.Encoding.UTF8.GetBytes(state.Answer.GetRawText());
                return ParseAnswer<T>(method, answer, expectValue: true)!;
            }
            going?.Invoke(state.Status, state.Progress);
            await Task.Delay(JobPause);
        }
    }

    public void Dispose() => handle.Dispose();


    public List<Project> Projects(bool includeArchived) => Call<List<Project>>("projects", new { include_archived = includeArchived });
    public Project CreateProject(string name) => Call<Project>("create_project", new { name });
    public Project CreateProjectFrom(NewProject draft) => Call<Project>("create_project_from", new { draft });
    public string SuggestProjectKey(string name) => Call<string>("suggest_project_key", new { name });
    public Project RenameProject(string id, string name) => Call<Project>("rename_project", new { id, name });
    public Project UpdateProject(Project project) => Call<Project>("update_project", new { project });
    public Project SaveProjectLabels(Project project, IEnumerable<TaskLabel> edits, IEnumerable<string> deleted) =>
        Call<Project>("save_project_labels", new { project, edits, deleted });
    public List<Project> MoveProject(string id, int index) => Call<List<Project>>("move_project", new { id, index = Index(index) });
    public Project SetProjectArchived(string id, bool archived) => Call<Project>("set_project_archived", new { id, archived });
    public void DeleteProject(string id) => Run("delete_project", new { id });


    public List<TaskLabel> Labels(string projectId) => Call<List<TaskLabel>>("labels", new { project_id = projectId });
    public TaskLabel CreateLabel(string projectId, string name, string color) => Call<TaskLabel>("create_label", new { project_id = projectId, name, color });
    public TaskLabel UpdateLabel(TaskLabel label) => Call<TaskLabel>("update_label", new { label });
    public void DeleteLabel(string id) => Run("delete_label", new { id });
    public TaskItem SetTaskLabels(string taskId, IEnumerable<string> labelIds) => Call<TaskItem>("set_task_labels", new { task_id = taskId, label_ids = labelIds.ToList() });


    public List<Lane> Lanes(string projectId) => Call<List<Lane>>("lanes", new { project_id = projectId });
    public Lane CreateLane(string projectId, string name, TaskStatus status) => Call<Lane>("create_lane", new { project_id = projectId, name, status });
    public Lane RenameLane(string id, string name) => Call<Lane>("rename_lane", new { id, name });
    public Lane SetLaneStatus(string id, TaskStatus status) => Call<Lane>("set_lane_status", new { id, status });
    public List<Lane> MoveLane(string id, int index) => Call<List<Lane>>("move_lane", new { id, index = Index(index) });
    public void DeleteLane(string id, string moveTasksTo) => Run("delete_lane", new { id, move_tasks_to = moveTasksTo });


    public CanvasFrame Dependencies(string projectId, string action, double x, double y, double width, double height) =>
        Call<CanvasFrame>("dependencies", new { project_id = projectId, action, x, y, width, height });
    public List<RepeatChoice> RepeatChoices(string? current) => Call<List<RepeatChoice>>("repeat_choices", new { current });
    public List<TaskItem> Tasks(string projectId) => Call<List<TaskItem>>("tasks", new { project_id = projectId });
    public TaskItem CreateTask(string laneId, string title, bool atTop, string? parentId = null) => Call<TaskItem>("create_task", new { lane_id = laneId, title, at_top = atTop, parent_id = parentId });
    public TaskItem UpdateTask(TaskItem task) => Call<TaskItem>("update_task_preserving_commit", new { task });
    public string Repository(string projectId) => Call<string>("project_repository", new { project_id = projectId });
    public void SetRepository(string projectId, string? path) => Run("set_project_repository", new { project_id = projectId, path });
    public TaskItem SetCommit(TaskItem task, string? id) => Call<TaskItem>("set_task_commit", new { task, commit_id = id });
    public CommitDetails CommitDetails(string projectId, string id) => Call<CommitDetails>("commit_details", new { project_id = projectId, id });
    public TaskItem UpdateTaskFrom(TaskItem baseTask, TaskItem edited) =>
        Call<TaskItem>("update_task_from", new { @base = baseTask, task = edited });
    public TaskItem MoveTask(string id, string laneId, int index) => Call<TaskItem>("move_task", new { id, lane_id = laneId, index = Index(index) });
    public TaskItem SetTaskStatus(string id, TaskStatus status) => Call<TaskItem>("set_task_status", new { id, status });
    public void DeleteTask(string id) => Run("delete_task", new { id });
    public TaskItem ArchiveTask(string id) => Call<TaskItem>("archive_task", new { id });
    public TaskItem RestoreTask(string id) => Call<TaskItem>("restore_task", new { id });
    public TaskItem ClaimTask(string id, string agent, bool force = false, string? claim = null) =>
        Call<TaskItem>("claim_task", new { id, agent, claim, force });
    public TaskItem ReleaseTask(string id, string? agent = null, string? claim = null) =>
        Call<TaskItem>("release_task", new { id, agent, claim });
    public TaskItem SetAgentSession(string id, AgentSession session, string? agent = null, string? claim = null) =>
        Call<TaskItem>("set_agent_session", new { id, session = session == AgentSession.None ? "" : session.ToString().ToLowerInvariant(), agent, claim });
    public List<TaskItem> ArchivedTasks(string projectId) => Call<List<TaskItem>>("archived_tasks", new { project_id = projectId });
    public List<TaskChange> TaskHistory(string taskId) => Call<List<TaskChange>>("task_history", new { task_id = taskId });
    public void RestoreChange(string change) => Run("restore_change", new { change });
    public List<TaskItem> Subtasks(string taskId) => Call<List<TaskItem>>("subtasks", new { task_id = taskId });

    public List<OutsideLink> OutsideLinks(string taskId) =>
        Call<List<OutsideLink>>("outside_links", new { task_id = taskId, connector = (string?)null });
    public List<ItemLink> ItemLinks(string? taskId = null) => Call<List<ItemLink>>("item_links", new { task_id = taskId });
    public ItemLink CreateItemLink(string sourceItem, LinkKind kind, string? targetItem, string? targetRef) =>
        Call<ItemLink>("create_item_link", new { source_item = sourceItem, kind, target_item = targetItem, target_ref = targetRef });
    public void DeleteItemLink(string id) => Run("delete_item_link", new { id });
    /// What is still open below an item, at any depth.
    public List<TaskItem> OpenSubtasks(string taskId) => Call<List<TaskItem>>("open_subtasks", new { task_id = taskId });
    /// Does to them what was done to the item: finishes or archives them.
    public int CloseSubtasks(string taskId) => Call<int>("close_subtasks", new { task_id = taskId });
    /// The open checklist lines of notes, from the top.
    public List<ChecklistStep> OpenSteps(string notes) => Call<List<ChecklistStep>>("open_steps", new { notes });
    /// Makes a subtask of one of them and takes it out of the notes; refused when that line changed meanwhile.
    public TaskItem SubtaskFromStep(string taskId, ChecklistStep step) =>
        Call<TaskItem>("subtask_from_step", new { task_id = taskId, line = step.Line, text = step.Text });
    public List<string> WaitingParents() => Call<List<string>>("waiting_parents", new { });
    public List<TaskItem> PartsFinished(List<string> waitingBefore) => Call<List<TaskItem>>("parts_finished", new { waiting_before = waitingBefore });

    public List<string> BlockedTaskIds(string? projectId = null) => Call<List<string>>("blocked_task_ids", new { project_id = projectId });

    public List<Attachment> Attachments(string taskId) => Call<List<Attachment>>("attachments", new { task_id = taskId });
    public List<AttachmentNote> AttachmentNotes(string taskId) =>
        Call<List<AttachmentNote>>("attachment_notes", new { task_id = taskId });
    public Attachment AddAttachment(string taskId, string sourcePath, string? filename = null) =>
        Call<Attachment>("add_attachment", new { task_id = taskId, source_path = sourcePath, filename });
    public void RemoveAttachment(string id) => Run("remove_attachment", new { id });
    public string AttachmentPath(string id) => NoteImages.NormalizeDisplayPath(Call<string>("attachment_path", new { id }));


    public SearchResults Search(string query, int limit) => Call<SearchResults>("search", new { query, limit = Index(limit) });
    public List<TaskItem> SearchTasks(string query, int limit) => Call<List<TaskItem>>("search_tasks", new { query, limit = Index(limit) });


    public List<Cycle> Cycles(string projectId) => Call<List<Cycle>>("cycles", new { project_id = projectId });
    public Cycle CreateCycle(string projectId, string name, string startDate, string endDate) =>
        Call<Cycle>("create_cycle", new { project_id = projectId, name, start_date = startDate, end_date = endDate });
    public Cycle UpdateCycle(Cycle cycle) => Call<Cycle>("update_cycle", new { cycle });
    public void DeleteCycle(string id) => Run("delete_cycle", new { id });


    public List<Module> Modules(string projectId) => Call<List<Module>>("modules", new { project_id = projectId });
    public Module CreateModule(string projectId, string name, string description) => Call<Module>("create_module", new { project_id = projectId, name, description });
    public Module UpdateModule(Module module) => Call<Module>("update_module", new { module });
    public Module SetModuleArchived(string id, bool archived) => Call<Module>("set_module_archived", new { id, archived });
    public void DeleteModule(string id) => Run("delete_module", new { id });


    public List<Pin> Pins(string projectId) => Call<List<Pin>>("pins", new { project_id = projectId });
    public Pin PinItem(PinKind kind, string itemId) => Call<Pin>("pin_item", new { kind, item_id = itemId });
    public void UnpinItem(PinKind kind, string itemId) => Run("unpin_item", new { kind, item_id = itemId });
    public List<Pin> MovePin(string id, int index) => Call<List<Pin>>("move_pin", new { id, index = Index(index) });


    public long DataVersion() => Call<long>("data_version", null);
    public string ExportJson() => Call<string>("export_json", null);
    public string ExportProjectJson(string projectId) => Call<string>("export_project_json", new { project_id = projectId });
    public ImportSummary ImportJson(string json, ImportMode mode) => Call<ImportSummary>("import_json", new { json, mode });
    public AttachmentCopies BackUpAttachments(bool copying) => Call<AttachmentCopies>("back_up_attachments", new { copying });
    public AttachmentCopies RestoreAttachments(string importedFile) =>
        Call<AttachmentCopies>("restore_attachments", new { imported_file = importedFile });


    private static uint Index(int value) => (uint)Math.Max(0, value);

    private void Run(string method, object? arguments)
    {
        var json = arguments is null ? null : JsonSerializer.Serialize(arguments, Json.Options);
        Native.Call(handle, method, json, utf8 => ParseAnswer<object>(method, utf8, expectValue: false));
    }

    private T Call<T>(string method, object? arguments)
    {
        var json = arguments is null ? null : JsonSerializer.Serialize(arguments, Json.Options);
        return Native.Call(handle, method, json, utf8 => ParseAnswer<T>(method, utf8, expectValue: true))!;
    }

    /// For a call that can answer with nothing.
    private T? CallOptional<T>(string method, object arguments) where T : class =>
        Native.Call(handle, method, JsonSerializer.Serialize(arguments, Json.Options), utf8 => ParseAnswer<T>(method, utf8, expectValue: true, allowNull: true));

    private static T? ParseAnswer<T>(string method, ReadOnlySpan<byte> utf8, bool expectValue, bool allowNull = false)
    {
        var reader = new Utf8JsonReader(utf8);
        if (!reader.Read() || reader.TokenType != JsonTokenType.StartObject)
        {
            throw new CoreException(CoreErrorKind.Storage, $"The store answered {method} with something other than an object.");
        }
        var hasOk = false;
        T? value = default;
        while (reader.Read() && reader.TokenType != JsonTokenType.EndObject)
        {
            if (reader.TokenType != JsonTokenType.PropertyName) continue;
            if (reader.ValueTextEquals("error"u8))
            {
                if (!reader.Read() || reader.TokenType != JsonTokenType.StartObject)
                {
                    throw new CoreException(CoreErrorKind.Storage, "The store reported an error.");
                }
                string? kindText = null;
                string? message = null;
                while (reader.Read() && reader.TokenType != JsonTokenType.EndObject)
                {
                    if (reader.TokenType != JsonTokenType.PropertyName) continue;
                    if (reader.ValueTextEquals("kind"u8))
                    {
                        reader.Read();
                        kindText = reader.TokenType == JsonTokenType.String ? reader.GetString() : null;
                    }
                    else if (reader.ValueTextEquals("message"u8))
                    {
                        reader.Read();
                        message = reader.TokenType == JsonTokenType.String ? reader.GetString() : null;
                    }
                    else
                    {
                        reader.Skip();
                    }
                }
                var kind = kindText switch
                {
                    "not_found" => CoreErrorKind.NotFound,
                    "invalid_input" => CoreErrorKind.InvalidInput,
                    "import" => CoreErrorKind.Import,
                    "bad_call" => CoreErrorKind.BadCall,
                    _ => CoreErrorKind.Storage,
                };
                throw new CoreException(kind, message ?? "The store reported an error.");
            }
            if (reader.ValueTextEquals("ok"u8))
            {
                if (!reader.Read()) break;
                hasOk = true;
                if (expectValue && reader.TokenType != JsonTokenType.Null)
                {
                    value = JsonSerializer.Deserialize<T>(ref reader, Json.Options);
                }
                else
                {
                    reader.Skip();
                }
            }
            else
            {
                reader.Read();
                reader.Skip();
            }
        }
        if (expectValue && (!hasOk || value is null && !allowNull))
        {
            throw new CoreException(CoreErrorKind.Storage, $"The store answered {method} with nothing.");
        }
        return value;
    }
}
