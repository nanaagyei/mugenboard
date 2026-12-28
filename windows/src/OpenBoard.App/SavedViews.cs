using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

/// The page of a view of all projects: what it shows now, project by project.
public sealed class SavedViewPage
{
    private readonly MainWindow shell;
    private readonly ScrollViewer scroll = new() { HorizontalScrollMode = ScrollMode.Disabled };

    public FrameworkElement Element => scroll;
    private AppModel Model => shell.Model;

    public SavedViewPage(MainWindow shell)
    {
        this.shell = shell;
        scroll.Id("view-page");
    }

    public void Render()
    {
        if (Model.OpenView is not { } view)
        {
            scroll.Content = Ui.Unavailable(ViewParts.Glyph, "This View Was Deleted", "Its work items are still in their projects.");
            return;
        }
        var found = Model.TasksOf(view);
        var count = found.Count == 1 ? "1 work item" : $"{found.Count} work items";
        var column = Ui.Column(20, Ui.Column(4, Ui.Title(view.Name).Id("view-title"), Ui.Text($"{count} in all projects", 14, null, Ui.TextSecondary)));
        if (view.IsPartial) column.Children.Add(Ui.Text(SavedView.PartialNote, 14, null, Ui.TextSecondary, wrap: true));
        foreach (var project in Model.Projects)
        {
            var tasks = found.Where(task => task.ProjectId == project.Id).ToList();
            if (tasks.Count == 0) continue;
            var list = Ui.Column(0, Ui.BodyStrong(project.Name).Margin(8, 0, 0, 8));
            foreach (var task in tasks) list.Children.Add(Row(task));
            column.Children.Add(Ui.Card(list));
        }
        if (found.Count == 0) column.Children.Add(Ui.Text("Nothing matches right now.", 14, null, Ui.TextSecondary));
        column.Padding = new Thickness(32, 28, 32, 32);
        column.MaxWidth = 1100;
        column.HorizontalAlignment = HorizontalAlignment.Left;
        // Left-aligned, the column would be only as wide as its longest line.
        column.SetBinding(FrameworkElement.WidthProperty, new Microsoft.UI.Xaml.Data.Binding { Source = scroll, Path = new PropertyPath("ViewportWidth") });
        scroll.Content = column;
    }

    private Button Row(TaskItem task)
    {
        var isDone = task.Status == TaskStatus.Done;
        var name = Model.Identifier(task);
        var row = Ui.Subtle(Ui.Columns("auto,auto,*,auto,auto",
            Parts.StatusIcon(task.Status).Margin(0, 0, 10, 0),
            Ui.Text(name, 12, FontWeights.Medium, Ui.TextSecondary).Width(64),
            Ui.Text(task.Title, 14, null, isDone ? Ui.TextSecondary : Ui.TextPrimary),
            task.Priority is Priority.Urgent or Priority.High ? Parts.PriorityIcon(task.Priority, done: isDone).Margin(8, 0, 0, 0) : null,
            task.DueDate is { } due ? Parts.DueChip(due, isDone).Margin(8, 0, 0, 0) : null), () => Model.Open(task));
        row.ContextFlyout = Parts.TaskMenu(shell, task);
        return row.Id($"view-task-{name}", task.Title);
    }
}

/// The rows, menus, and dialogs of saved views.
public static class ViewParts
{
    public const string Glyph = "\uE71C";

    public static MenuFlyout Menu(AppModel model, SavedView view) => Ui.LazyMenu(() => Ui.Menu(
        Ui.Item("Rename…", () => model.ViewBeingSaved = new ViewDraft(view), "\uE8AC", "view-rename"),
        model.CanUseFilterFor(view) ? Ui.Item("Use the Filter That Is On", () => model.UseFilterFor(view), Glyph, "view-use-filter") : null,
        Ui.Item("Move Up", () => model.MoveView(view, -1), "\uE74A", enabled: model.PlaceOf(view, -1) is not null),
        Ui.Item("Move Down", () => model.MoveView(view, 1), "\uE74B", enabled: model.PlaceOf(view, 1) is not null),
        Ui.Item("Delete…", () => model.ViewPendingDeletion = view, "\uE74D", "view-delete")));

    public static ContentDialog Save(AppModel model, ViewDraft draft)
    {
        var name = new TextBox { Header = "Name", PlaceholderText = "My bugs", Text = draft.View.Name, MaxLength = 60 }.Id("view-name");
        var projects = new ComboBox { Header = "Shows", HorizontalAlignment = HorizontalAlignment.Stretch }.Id("view-projects");
        projects.Items.Add("This project");
        projects.Items.Add("All projects");
        projects.SelectedIndex = 0;
        var note = Ui.Text(draft.Everywhere is null
            ? "Keeps the filter that is on, for this project: its labels, modules, and people aren’t in the others."
            : "Keeps the filter that is on, under Views in the sidebar.", 13, null, Ui.TextSecondary, wrap: true);
        var content = Ui.Column(12, name, draft.IsNew && draft.Everywhere is not null ? projects : null, draft.IsNew ? note : null).Width(380);
        var dialog = Dialog(draft.IsNew ? "Save View" : "Rename View", content).Id("view-editor");
        void Update() => dialog.IsPrimaryButtonEnabled = name.Text.Trim().Length > 0;
        name.TextChanged += (_, _) => Update();
        name.Loaded += (_, _) => name.Focus(FocusState.Programmatic);
        Update();
        dialog.PrimaryButtonClick += (_, e) =>
        {
            if (!model.SaveView(draft, name.Text.Trim(), projects.SelectedIndex == 1)) e.Cancel = true;
        };
        return dialog;
    }

    /// Words the title, notes, or id of an item must have to show on the board.
    public static ContentDialog Words(AppModel model)
    {
        var words = new TextBox { Header = "Words", PlaceholderText = "header phone", Text = model.Filter.Words }.Id("filter-words-text");
        words.Loaded += (_, _) => { words.Focus(FocusState.Programmatic); words.SelectAll(); };
        var note = Ui.Text("Shows the items with all of these words in the title, the notes, or the ID.", 13, null, Ui.TextSecondary, wrap: true);
        var dialog = Dialog("Filter by Words", Ui.Column(12, words, note).Width(380)).Id("filter-words-editor");
        dialog.PrimaryButtonClick += (_, _) => model.Filter = model.Filter with { Words = words.Text.Trim() };
        return dialog;
    }

    private static ContentDialog Dialog(string title, UIElement content) => new()
    {
        Title = title,
        Content = content,
        PrimaryButtonText = "Save",
        CloseButtonText = "Cancel",
        DefaultButton = ContentDialogButton.Primary,
    };
}
