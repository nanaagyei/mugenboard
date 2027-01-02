namespace OpenBoard.Core;

public sealed record PaletteCommand(string Id, string Title, string Glyph, string? Shortcut, string Keywords, Action<AppModel> Run)
{
    public bool Matches(IEnumerable<string> words)
    {
        var haystack = Split(Title + " " + Keywords);
        return words.All(word => haystack.Any(part => part.StartsWith(word, StringComparison.Ordinal)));
    }

    private static List<string> Split(string text)
    {
        var parts = new List<string>();
        var current = new System.Text.StringBuilder();
        foreach (var c in text.ToLowerInvariant())
        {
            if (char.IsLetterOrDigit(c)) current.Append(c);
            else if (current.Length > 0)
            {
                parts.Add(current.ToString());
                current.Clear();
            }
        }
        if (current.Length > 0) parts.Add(current.ToString());
        return parts;
    }

    public static string[] Words(string query) =>
        query.ToLowerInvariant().Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);

    public static List<PaletteCommand> Matching(AppModel model, string query)
    {
        var words = Words(query);
        return words.Length == 0 ? new List<PaletteCommand>() : Available(model).Where(command => command.Matches(words)).ToList();
    }

    public static List<PaletteCommand> Available(AppModel model)
    {
        PaletteCommand C(string id, string title, string glyph, string? shortcut, string keywords, Action<AppModel> run) =>
            new(id, title, glyph, shortcut, keywords, run);
        var commands = new List<PaletteCommand>
        {
            C("run-connectors", "Run All Connectors", "\uE895", "Ctrl+F5", "sync refresh integrations", m => m.Connectors.RunAll()),
            C("new-task", "New Work Item…", "", "Ctrl+N", "create add task issue", m => m.BeginNewTask()),
            C("quick-add", "Quick Add…", "\uE765", "Ctrl+Shift+Space", "create new task line fast", m => m.BeginQuickAdd()),
            C("new-project", "New Project…", "", "Ctrl+Shift+N", "create add space", m => m.BeginNewProject()),
            C("add-github", "Add from GitHub…", "\uE896", "Ctrl+Alt+Shift+N", "new project repository issues link", m => m.AddFromGitHub()),
            C("sharing-guide", "Sharing Guide", "\uE897", "", "team share invite join steps help", m => m.SharingSheet = new SharingSheet.Guide()),
            C("home", "Go to Home", "", "Ctrl+0", "", m => m.Destination = Destination.Home),
            C("inbox", "Go to Inbox", "\uE715", "Ctrl+Alt+N", "mentions comments answers assigned notifications", m => m.ShowInbox()),
            C("agents", "Go to Agents", "\uE99A", "Ctrl+Shift+J", "ai runs waiting review claude codex", m => m.Destination = Destination.Agents),
            C("usage-limits", "Weekly Limits…", "\uE823", "Ctrl+Shift+L", "ai usage tokens hours agents queue budget", m => m.IsSettingUsageLimits = true),
            C("all-projects", "All Projects…", "", "Ctrl+P", "list switch go projects", m => m.ShowProjectList()),
            C("join", "Join a Shared Project…", "\uE716", "Ctrl+Alt+J", "invitation link paste people", m => m.SharingSheet = new SharingSheet.Join("")),
            C("manage", "Manage Projects…", "", "Ctrl+Alt+P", "archive restore reorder", m => m.IsManagingProjects = true),
            C("sidebar", model.IsSidebarVisible ? "Hide Sidebar" : "Show Sidebar", "", "Ctrl+S", "toggle", m => m.ToggleSidebar()),
            C("frame", model.ShowsPageFrame ? "Hide Page Frame" : "Show Page Frame", "", "Ctrl+Alt+F", "toggle border window",
                m => m.ShowsPageFrame = !m.ShowsPageFrame),
        };

        if (model.CanSaveView) commands.Add(C("save-view", "Save View…", "\uE71C", "Ctrl+Shift+V", "filter keep", m => m.BeginSavingView()));
        foreach (var view in model.Attempt(() => model.Store.Views(null)) ?? new())
            commands.Add(C($"view-{view.Id}", view.Name, "\uE71C", null, "view filter", m => m.Show(view)));
        if (!model.HasInbox) commands.RemoveAll(command => command.Id == "inbox");
        if (model.Inbox.Unread > 0)
            commands.Add(C("inbox-read", "Mark Inbox as Read", "\uE8C3", null, "seen mentions comments", m => m.MarkInboxRead()));

        if (model.SpaceProject is { } project)
        {
            var name = project.Name;
            commands.AddRange(new[]
            {
                C("theme", $"Edit Theme of {name}…", "", "Ctrl+Shift+T", "color colour gradient grain", m => m.EditTheme(project)),
                C("icon", $"Change Icon of {name}…", "", "Ctrl+Alt+I", "emoji symbol", m => m.ChangeIcon(project)),
                C("rename-project", $"Rename {name}", "", "Ctrl+Alt+R", "project", m => m.BeginRename(project)),
                C("settings", $"Project Settings for {name}…", "", "Ctrl+Alt+,", "key labels", m => m.ProjectBeingEdited = project),
                C("module", $"New Module in {name}…", "", "Ctrl+Alt+M", "create", m => m.NewModule(project)),
                C("archived-items", $"Archived Work Items in {name}…", "", null, "restore", m => m.ArchiveProjectId = project.Id),
                C("archive", $"Archive {name}", "", "Ctrl+Alt+A", "", m => m.ArchiveProject(project)),
            });
            commands.Add(C("planning", "Planning Helpers…", "\uE99A", "Ctrl+7", "ai break down draft tidy update ask suggest", m => m.IsPlanning = true));
            commands.Add(C("github", $"GitHub for {name}…", "\uE943", "Ctrl+Alt+G", "connect repository import issues link", m => m.ShowGitHub(project)));
            if (model.CanSyncGitHub(project))
                commands.Add(C("github-sync", $"Sync {name} with GitHub Now", "\uE895", "Ctrl+Alt+Y", "refresh issues pull requests",
                    m => _ = m.SyncGitHubAndTell(project)));
            commands.Add(C("people", $"People in {name}…", "\uE716", "Ctrl+Shift+H", "shared invite members add person", m => m.SharingSheet = new SharingSheet.People(project)));
            if (model.CanInvite(project))
                commands.Add(C("invite", $"Invite Someone to {name}…", "\uE8FA", "Ctrl+Alt+H", "share link people",
                    m => m.SharingSheet = new SharingSheet.Invite(project, ForMe: false)));
            if (model.CanSyncShared(project))
                commands.Add(C("sync-shared", $"Sync {name} Now", "\uE895", "Ctrl+Alt+S", "shared send get", m => _ = m.SyncShared(project)));
            if (model.News.Entries.Count > 0)
                commands.Add(C("news-read", $"Mark Changes in {name} as Read", "\uE8C3", "Ctrl+Alt+W", "news seen activity others", m => m.MarkNewsRead()));
            commands.Add(model.IsShared(project)
                ? C("leave", $"Leave {name}…", "\uE89B", null, "stop sharing", m => m.SharingSheet = new SharingSheet.Leave(project))
                : C("share", $"Share {name}…", "\uE72D", "Ctrl+Shift+S", "people invite project", m => m.ShowSharing(project)));
            for (var index = 0; index < ProjectTabs.All.Length; index++)
            {
                var tab = ProjectTabs.All[index];
                if (tab == ProjectTab.Activity && !model.HasActivity(project.Id)) continue;
                commands.Add(C($"tab-{tab}", $"Go to {tab.Title()}", tab.Glyph(), $"Ctrl+{index + 1}", name, m =>
                {
                    m.Destination = Destination.Project(project.Id);
                    m.ProjectTab = tab;
                }));
            }
            foreach (var layout in new[] { WorkLayout.Kanban, WorkLayout.List })
            {
                commands.Add(C($"layout-{AppSettings.RawValue(layout)}", $"Show Work Items as {layout.Title()}", layout.Glyph(), null,
                    "board view layout", m =>
                    {
                        m.Settings.Set(SettingKey.WorkLayout, layout);
                        m.Destination = Destination.Project(project.Id);
                        m.ProjectTab = ProjectTab.WorkItems;
                    }));
            }
        }

        foreach (var other in model.Projects)
        {
            commands.Add(C($"switch-{other.Id}", $"Switch to {other.Name}", "", null, other.Key + " project space",
                m => m.Pager.Show(other.Id, m)));
        }

        if (model.SelectedTask is { } task)
        {
            var id = model.Identifier(task);
            var pinned = model.IsPinned(PinKind.Task, task.Id, task.ProjectId);
            commands.AddRange(new[]
            {
                C("task-rename", $"Rename {id}", "", "Ctrl+Shift+R", "title task", m => m.RenamingTaskId = task.Id),
                C("task-done", $"Mark {id} as Done", "", "Ctrl+Enter", "complete finish close", m => m.SetTaskStatus(TaskStatus.Done, task)),
                C("task-pin", pinned ? $"Unpin {id} from Sidebar" : $"Pin {id} to Sidebar", "", null, "task", m =>
                {
                    if (m.IsPinned(PinKind.Task, task.Id, task.ProjectId)) m.Unpin(PinKind.Task, task.Id);
                    else m.PinItem(PinKind.Task, task.Id);
                }),
                C("task-archive", $"Archive {id}", "", null, "hide remove task", m => m.ArchiveTask(task)),
                C("task-delete", $"Delete {id}…", "", null, "remove task", m => m.RequestDelete(task)),
            });
            if (!model.IsMine(task))
                commands.Add(C("task-assign-me", $"Assign {id} to Me", "\uE77B", "Ctrl+Shift+M", "assignee person take", m => m.AssignToMe(task)));
            foreach (var member in model.PeopleIn(task.ProjectId).Where(member => !member.IsMe && member.Id != task.AssigneeId))
                commands.Add(C($"task-assign-{member.Id}", $"Assign {id} to {member.Name}", "\uE77B", null, "assignee person give", m => m.Assign(task, member.Id)));
            if (task.AssigneeId is not null)
                commands.Add(C("task-unassign", $"Unassign {id}", "\uE77B", null, "assignee person no one", m => m.Assign(task, null)));
            foreach (var clash in model.ClashesOf(task))
                commands.Add(C($"both-{clash.Field}", $"View Both Versions of the {clash.Field} of {id}…", "\uE8D4", "Ctrl+Alt+V", $"changed too {clash.Who}",
                    m => m.SharingSheet = new SharingSheet.Both(task, clash)));
            if (model.CanStartWork(task))
                commands.Add(C("start-work", $"Start Work on {id}…", "\uE768", "Ctrl+Alt+B", "git branch folder worktree", m => m.TaskStartingWork = task));
            if (model.CanStartAgent(task))
                commands.Add(C("start-agent", $"Start with Agent on {id}…", "\uE99A", "Ctrl+Shift+B", "ai claude codex brief terminal", m => m.TaskStartingAgent = task));
            if (model.CanQueue(task))
                commands.Add(C("queue-task", $"Add {id} to the Agents’ Queue…", "\uE8FD", "Ctrl+Shift+Q", "ai line up claude codex", m => m.TasksBeingQueued = new[] { task }));
            if (model.RunToReview(task) is { } review)
                commands.Add(C("review-agent", $"Review Agent’s Work on {id}…", "\uE99A", "Ctrl+Shift+Y", "ai accept changes discard", m => m.RunBeingReviewed = review));
            if (model.CanCreateGitHubIssue(task))
                commands.Add(C("create-issue", $"Create GitHub Issue of {id}…", "\uE943", "Ctrl+Alt+U", "send", m => m.TaskBecomingIssue = task));
            if (task.AgentSession.Holds())
                commands.Add(C("task-release", $"Release {id} from {task.Agent}", "\uE945", "Ctrl+Alt+L", "agent claim unclaim",
                    m => m.ReleaseTask(task)));
            foreach (var lane in model.LanesFor(task.ProjectId).Where(lane => lane.Id != task.LaneId))
            {
                commands.Add(C($"task-lane-{lane.Id}", $"Move {id} to {lane.Name}", lane.Status.Glyph(), null, "status lane",
                    m => m.MoveTask(task.Id, lane, 0)));
            }
            foreach (var priority in Names.Priorities.Where(priority => priority != task.Priority))
            {
                commands.Add(C($"task-priority-{priority}", $"Set {id} Priority to {priority.Title()}", "", null,
                    "urgent important", m => m.SetPriority(priority, task)));
            }
        }
        return commands;
    }
}
