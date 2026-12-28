namespace OpenBoard.Core;

/// When something is due, counted from today. `None` is without a date.
public enum DueWindow { Late, Today, Week, None }

/// What a board shows. The core decides what passes, so every app shows the same.
public sealed record TaskFilter
{
    public List<string> LabelIds { get; init; } = new();
    public List<string> ModuleIds { get; init; } = new();
    public List<Priority> Priorities { get; init; } = new();
    public List<TaskKind> Kinds { get; init; } = new();
    public List<TaskStatus> Statuses { get; init; } = new();
    public List<DueWindow> Due { get; init; } = new();
    /// Member ids; the empty one stands for items that are nobody's, "me" for the person here.
    public List<string> People { get; init; } = new();
    public bool Blocked { get; init; }
    public string Words { get; init; } = "";

    /// The same for two filters that let the same through, whatever order things were picked in.
    public string Key => string.Join('|', Sorted(LabelIds), Sorted(ModuleIds), Sorted(Priorities), Sorted(Kinds), Sorted(Statuses), Sorted(Due),
        // The empty one has to count.
        Sorted(People.Select(id => $"[{id}]")), Blocked, Words.Trim());

    public bool IsActive => Key != Nothing;

    private static readonly string Nothing = new TaskFilter().Key;

    private static string Sorted<T>(IEnumerable<T> values) => string.Join(',', values.Select(value => $"{value}").Order(StringComparer.Ordinal));
}

/// A filter with a name.
public sealed record SavedView
{
    /// Empty for one that isn't saved yet.
    public string Id { get; init; } = "";
    /// Null for a view of all projects.
    public string? ProjectId { get; init; }
    public string Name { get; init; } = "";
    public TaskFilter Filter { get; init; } = new();
    public bool IsList { get; init; }
    /// A label, module, or person in it is gone, so it may show less than it did.
    public bool IsPartial { get; init; }

    public const string PartialNote = "A label, module, or person of this view is gone. Set its filter again, or delete it.";
}

/// The view a dialog is naming. `Everywhere` is the filter as every project can use it, or null when it needs
/// this project's labels, modules, or people.
public sealed record ViewDraft(SavedView View, TaskFilter? Everywhere = null)
{
    public bool IsNew => View.Id.Length == 0;
}

/// Filters and saved views.
public sealed partial class AppModel
{
    private TaskFilter filter = new();
    private HashSet<string>? passing;

    public TaskFilter Filter
    {
        get => filter;
        set
        {
            filter = value;
            ReloadPassing();
            Changed(nameof(HasActiveFilters));
            Changed("Filters");
        }
    }

    public HashSet<Priority> PriorityFilter { get => filter.Priorities.ToHashSet(); set => Filter = filter with { Priorities = value.ToList() }; }
    public HashSet<string> LabelFilter { get => filter.LabelIds.ToHashSet(); set => Filter = filter with { LabelIds = value.ToList() }; }
    public HashSet<TaskKind> KindFilter { get => filter.Kinds.ToHashSet(); set => Filter = filter with { Kinds = value.ToList() }; }
    public HashSet<string> ModulesFilter { get => filter.ModuleIds.ToHashSet(); set => Filter = filter with { ModuleIds = value.ToList() }; }
    public HashSet<TaskStatus> StatusFilter { get => filter.Statuses.ToHashSet(); set => Filter = filter with { Statuses = value.ToList() }; }
    public HashSet<DueWindow> DueFilter { get => filter.Due.ToHashSet(); set => Filter = filter with { Due = value.ToList() }; }
    /// Member ids; the empty one stands for items that are nobody's.
    public HashSet<string> PersonFilter { get => filter.People.ToHashSet(); set => Filter = filter with { People = value.ToList() }; }
    /// The module, while the board shows just one.
    public string? ModuleFilter
    {
        get => filter.ModuleIds.Count == 1 ? filter.ModuleIds[0] : null;
        set => Filter = filter with { ModuleIds = value is null ? new() : new() { value } };
    }

    public bool HasActiveFilters => filter.IsActive;

    public void ClearFilters() => Filter = new TaskFilter();

    public bool MatchesFilters(TaskItem task) => passing?.Contains(task.Id) ?? true;

    private void ReloadPassing() => passing = destination.ProjectId is { } project && filter.IsActive
        ? (Attempt(() => Store.FilterTasks(project, filter)) ?? new()).ToHashSet()
        : null;

    /// The open project's views, then those of all projects.
    public IReadOnlyList<SavedView> Views { get; private set; } = Array.Empty<SavedView>();

    public IReadOnlyList<SavedView> ViewsFor(string projectId) =>
        projectId == destination.ProjectId ? Views : Attempt(() => Store.Views(projectId)) ?? new();

    /// The view that is open: its filter is on, or its page shows.
    public SavedView? OpenView
    {
        get
        {
            if (destination.ViewId is { } id) return Views.FirstOrDefault(view => view.Id == id);
            if (destination.ProjectId is null || ProjectTab != ProjectTab.WorkItems || !filter.IsActive) return null;
            var key = filter.Key;
            return Views.FirstOrDefault(view => view.ProjectId is not null && view.Filter.Key == key);
        }
    }

    /// Takes the views and what passes from the store, and what was deleted since out of the filter. An open
    /// view keeps its filter: without the label it was about it would show everything.
    private void ReloadViews()
    {
        Views = Attempt(() => Store.Views(destination.ProjectId)) ?? new();
        if (filter.IsActive && OpenView is null)
        {
            filter = filter with
            {
                LabelIds = filter.LabelIds.Where(labelsById.ContainsKey).ToList(),
                ModuleIds = filter.ModuleIds.Where(modulesById.ContainsKey).ToList(),
            };
        }
        ReloadPassing();
    }

    public List<TaskItem> TasksOf(SavedView view) => Attempt(() => Store.ViewTasks(view.Id)) ?? new();

    public void Show(SavedView view)
    {
        if (view.ProjectId is not { } projectId)
        {
            Destination = Destination.View(view.Id);
            return;
        }
        Destination = Destination.Project(projectId);
        ProjectTab = ProjectTab.WorkItems;
        Settings.Set(SettingKey.WorkLayout, view.IsList ? WorkLayout.List : WorkLayout.Kanban);
        Filter = view.Filter;
    }

    private ViewDraft? viewBeingSaved;
    public ViewDraft? ViewBeingSaved
    {
        get => viewBeingSaved;
        set { if (Set(ref viewBeingSaved, value) && value is not null) Opened(Presentation.SaveView); }
    }

    private SavedView? viewPendingDeletion;
    public SavedView? ViewPendingDeletion
    {
        get => viewPendingDeletion;
        set { if (Set(ref viewPendingDeletion, value) && value is not null) Opened(Presentation.ViewDeletion); }
    }

    private bool isFilteringByWords;
    public bool IsFilteringByWords
    {
        get => isFilteringByWords;
        set { if (Set(ref isFilteringByWords, value) && value) Opened(Presentation.FilterWords); }
    }

    public bool CanSaveView => destination.ProjectId is not null && ProjectTab == ProjectTab.WorkItems && filter.IsActive;

    private bool ShowsList => Settings.Choice(SettingKey.WorkLayout, WorkLayout.Kanban) == WorkLayout.List;

    public void BeginSavingView()
    {
        if (!CanSaveView) return;
        ViewBeingSaved = new ViewDraft(new SavedView { ProjectId = destination.ProjectId, Filter = filter, IsList = ShowsList }, FilterForAllProjects());
    }

    /// The person here has another id in every project, so there they are "me".
    private TaskFilter? FilterForAllProjects()
    {
        var people = filter.People.Select(id => People.Any(member => member.IsMe && member.Id == id) ? "me" : id).ToList();
        return filter.LabelIds.Count == 0 && filter.ModuleIds.Count == 0 && people.All(id => id is "" or "me") ? filter with { People = people } : null;
    }

    /// False when the core refused it (the name is taken), which shows as an error.
    public bool SaveView(ViewDraft draft, string name, bool isForAll)
    {
        var view = draft.View with { Name = name };
        if (isForAll && draft.Everywhere is { } everywhere) view = view with { ProjectId = null, Filter = everywhere };
        if (Attempt(() => Store.SaveView(view)) is not { } saved) return false;
        ReloadTasks();
        if (draft.IsNew) Show(saved);
        return true;
    }

    /// Whether the filter that is on could become the filter of `view`.
    public bool CanUseFilterFor(SavedView view) => CanSaveView && view.ProjectId == destination.ProjectId && OpenView?.Id != view.Id;

    public void UseFilterFor(SavedView view)
    {
        Attempt(() => { Store.SaveView(view with { Filter = filter, IsList = ShowsList }); });
        ReloadTasks();
    }

    /// Where `view` would be after a step up or down among those of the same project, or null at the end.
    public int? PlaceOf(SavedView view, int step)
    {
        var places = (view.ProjectId is { } project ? ViewsFor(project) : Views).Where(other => other.ProjectId == view.ProjectId).ToList();
        var index = places.FindIndex(other => other.Id == view.Id);
        return index >= 0 && index + step >= 0 && index + step < places.Count ? index + step : null;
    }

    public void MoveView(SavedView view, int step)
    {
        if (PlaceOf(view, step) is not { } index) return;
        Attempt(() => { Store.MoveView(view.Id, index); });
        ReloadTasks();
    }

    public void DeleteView(SavedView view)
    {
        Attempt(() => { Store.DeleteView(view.Id); });
        if (destination.ViewId == view.Id) Destination = Destination.Home;
        ReloadTasks();
    }
}
