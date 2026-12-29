using System.Diagnostics;
using System.Globalization;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using OpenBoard.Core;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;
using Windows.Storage.Pickers;
using Windows.Storage.Streams;
using Windows.System;

namespace OpenBoard.App;

public sealed class TaskPanel
{
    private static readonly TimeSpan TypingPause = TimeSpan.FromSeconds(2);
    private const long MaxPreviewImageBytes = 20 * 1024 * 1024;

    private readonly MainWindow shell;
    private readonly StackPanel commit = new() { Spacing = 6 };
    private readonly Grid root = new() { Padding = new Thickness(12, 12, 12, 0) };
    private readonly SelectorBar tabs = new();
    private readonly SelectorBarItem detailsTab = new() { Text = "Details" };
    private readonly SelectorBarItem historyTab = new() { Text = "History" };
    private readonly ScrollViewer detailsScroll = new() { HorizontalScrollMode = ScrollMode.Disabled };
    private readonly ScrollViewer historyScroll = new() { HorizontalScrollMode = ScrollMode.Disabled };
    private readonly TextBlock breadcrumb = Ui.Caption("");
    private readonly FontIcon breadcrumbChevron = Ui.Icon("", 9, Ui.TextTertiary);
    private readonly TextBlock identifier = Ui.Text("", 12, FontWeights.SemiBold, null).Id("panel-id");
    private readonly TextBlock notesHeading = Ui.BodyStrong("Notes");
    private readonly TextBlock attachmentsHeading = Ui.BodyStrong("Attachments");
    private readonly TextBlock attachmentsCount = Ui.Caption("");
    private readonly List<FontIcon> propertyIcons = new();
    private readonly List<TextBlock> propertyLabels = new();
    private readonly TextBox title = new() { TextWrapping = TextWrapping.Wrap, FontSize = 17, FontWeight = FontWeights.SemiBold, PlaceholderText = "Title", AcceptsReturn = false };
    private readonly Button saveTitle;
    private readonly ComboBox status = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox kind = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox priority = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox module = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox parent = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly CalendarDatePicker due = new() { HorizontalAlignment = HorizontalAlignment.Stretch, PlaceholderText = "No due date" };
    private readonly Button clearDue;
    private readonly DropDownButton repeat = new();
    private readonly ComboBox remind = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly TimePicker remindAt = new TimePicker { Width = 180, HorizontalAlignment = HorizontalAlignment.Left }.Narrow();
    private readonly FrameworkElement remindRow;
    private readonly FlowPanel labels = new() { Spacing = 4 };
    private readonly StackPanel agent = new() { Orientation = Orientation.Horizontal, Spacing = 8 };
    private FrameworkElement? agentRow;
    private readonly ComboBox assignee = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly FrameworkElement assigneeRow;
    /// What someone else changed at the same time.
    private readonly StackPanel clashes = new() { Spacing = 6 };
    private readonly Border clashesCard;
    private readonly Button saveNotes;
    private readonly Button attachImage;
    private readonly StackPanel noteImages = new() { Spacing = 8, Visibility = Visibility.Collapsed };
    private string? lastNoteImagesKey;
    private int noteImagesGeneration;
    private readonly StackPanel attachments = new() { Spacing = 6 };
    private readonly Border attachmentsCard;
    private readonly FlowPanel outsideLinks = new() { Spacing = 6 };
    private readonly Border outsideLinksCard;
    private readonly StackPanel gitHub = new() { Spacing = 8 };
    private readonly Border gitHubCard;
    private string? lastAttachmentsKey;
    private int attachmentsGeneration;
    private readonly MarkdownEditor notes;
    private readonly CommentsView comments;
    private readonly Border commentsCard;
    private readonly StackPanel links = new() { Spacing = 6 };
    private readonly StackPanel subtasks = new() { Spacing = 4 };
    private readonly TextBlock subtasksSummary = Ui.Caption("");
    private readonly DropDownButton steps = new() { Content = "From the Checklist" };
    private readonly TextBox newSubtask = new() { PlaceholderText = "Add a subtask…", AcceptsReturn = false };
    private readonly StackPanel dates = new() { Spacing = 4 };
    private readonly DispatcherTimer pause = new() { Interval = TypingPause };
    private string? taskId;
    private string loadedTitle = "";
    private string loadedNotes = "";
    private bool? renderedDark;
    private bool syncing;
    private bool showsHistory;
    private bool showsRuns;
    private readonly SelectorBarItem runsTab = new() { Text = "Runs" };
    private readonly TaskRunsView runs;
    private long dataRevision;
    private string? lastRenderKey;
    private string? cachedHistoryKey;
    private IReadOnlyList<TaskChange>? cachedHistory;

    public FrameworkElement Element => root;
    private AppModel Model => shell.Model;

    public TaskPanel(MainWindow shell)
    {
        this.shell = shell;
        Model.Reloaded += () => dataRevision++;
        runs = new TaskRunsView(shell);
        comments = new CommentsView(shell);
        commentsCard = Group(comments.Element);
        notes = new MarkdownEditor(shell) { Placeholder = "Add notes…" };
        root.Id("task-panel", "Work item panel");
        root.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Escape) return;
            if (notes.IsLinkBarOpen)
            {
                notes.CancelLink();
                e.Handled = true;
                return;
            }
            if (notes.IsEditing)
            {
                notes.EndEditing();
                e.Handled = true;
                return;
            }
            Model.SelectedTaskId = null;
            e.Handled = true;
        };
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });

        tabs.Items.Add(detailsTab);
        tabs.Items.Add(historyTab);
        tabs.SelectedItem = detailsTab;
        detailsTab.Id("panel-tab-details");
        historyTab.Id("panel-tab-history");
        runsTab.Id("panel-tab-runs");
        tabs.SelectionChanged += (_, _) =>
        {
            showsHistory = tabs.SelectedItem == historyTab;
            showsRuns = tabs.SelectedItem == runsTab;
            ShowTab();
        };
        var expand = Ui.IconButton("", "Open in a larger window (Ctrl+O)", () =>
        {
            if (Model.SelectedTask is { } task) Model.OpenInSheet(task);
        }, 12).Id("panel-expand");
        var close = Ui.IconButton("", "Close (Esc)", () => Model.SelectedTaskId = null, 12).Id("panel-close");
        var more = Ui.IconButton("", "More", () => { }, 12).Id("panel-more");
        more.Click += (_, _) =>
        {
            if (Model.SelectedTask is { } task) Parts.TaskMenu(shell, task).ShowAt(more);
        };
        root.Children.Add(Ui.Columns("*,auto,auto,auto", tabs, expand, more, close));

        saveTitle = SaveButton(SaveText).Id("panel-save-title");
        saveNotes = SaveButton(SaveText).Id("panel-save-notes");
        attachImage = Ui.IconButton("\uEB9F", "Attach local image (Ctrl+Shift+G)", AttachImageAsync, 12).Id("panel-attach-image");
        var isTitleComposing = Ui.TrackComposition(title, TextEdited);
        title.Id("panel-title");
        title.TextChanged += (_, _) =>
        {
            if (!isTitleComposing()) TextEdited();
        };
        title.KeyDown += (_, e) =>
        {
            if (isTitleComposing()) return;
            if (e.Key == VirtualKey.Enter)
            {
                e.Handled = true;
                SaveText();
            }
        };
        title.LostFocus += (_, _) => SaveText();
        notes.Changed += TextEdited;
        notes.FocusLost += SaveText;
        notes.Element.Id("panel-notes", "Notes");
        pause.Tick += (_, _) =>
        {
            pause.Stop();
            SaveText();
        };

        PopulateStaticChoices();
        status.Id("panel-status");
        kind.Id("panel-type");
        priority.Id("panel-priority");
        module.Id("panel-module");
        due.Id("panel-due");
        assignee.Id("panel-assignee");
        assignee.SelectionChanged += (_, _) =>
        {
            if (syncing || Model.SelectedTask is not { } task || assignee.SelectedItem is not ComboBoxItem item) return;
            Model.Assign(task, item.Tag as string);
        };
        status.SelectionChanged += (_, _) =>
        {
            if (syncing || Model.SelectedTask is not { } task || status.SelectedItem is not ComboBoxItem { Tag: Lane lane } || lane.Id == task.LaneId) return;
            Model.MoveTask(task.Id, lane, 0);
        };
        kind.SelectionChanged += (_, _) =>
        {
            if (syncing || Model.SelectedTask is not { } task || kind.SelectedItem is not ComboBoxItem { Tag: TaskKind value }) return;
            Model.Save(task with { Kind = value }, task);
        };
        priority.SelectionChanged += (_, _) =>
        {
            if (syncing || Model.SelectedTask is not { } task || priority.SelectedItem is not ComboBoxItem { Tag: Priority value }) return;
            Model.SetPriority(value, task);
        };
        module.SelectionChanged += (_, _) =>
        {
            if (syncing || Model.SelectedTask is not { } task || module.SelectedItem is not ComboBoxItem item) return;
            Model.Save(task with { ModuleId = item.Tag as string }, task);
        };
        parent.Id("panel-parent");
        parent.SelectionChanged += (_, _) =>
        {
            if (syncing || Model.SelectedTask is not { } task || parent.SelectedItem is not ComboBoxItem item) return;
            var nextParent = item.Tag as string;
            if (nextParent == task.ParentId) return;
            Model.Save(task with { ParentId = nextParent }, task);
        };
        steps.Id("panel-steps").Tip("Make a subtask of a checklist line in the notes");
        newSubtask.Id("panel-new-subtask");
        newSubtask.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Enter || Model.SelectedTask is not { } task) return;
            e.Handled = true;
            if (Model.AddSubtask(task, newSubtask.Text)) newSubtask.Text = "";
        };
        due.DateChanged += (_, _) =>
        {
            if (syncing || Model.SelectedTask is not { } task) return;
            var day = due.Date is { } date ? Day.String(date.DateTime) : null;
            if (day != task.DueDate) Model.Save(task with { DueDate = day }, task);
        };
        remind.Id("panel-remind", "Remind me");
        remindAt.Id("panel-remind-at", "Time of the reminder");
        foreach (var choice in new[] { "Off", "On the day", "The day before" }) remind.Items.Add(new ComboBoxItem { Content = Ui.Text(choice) });
        void SaveReminder()
        {
            if (syncing || Model.SelectedTask is not { } task) return;
            var chosen = remind.SelectedIndex;
            Model.SetReminder(task.Id, chosen <= 0 ? null : new() { DaysBefore = chosen - 1, Minute = (int)remindAt.Time.TotalMinutes });
        }
        remind.SelectionChanged += (_, _) => SaveReminder();
        remindAt.TimeChanged += (_, _) => SaveReminder();
        remindRow = Property("Remind me", "\uE823", Ui.Column(6, remind, remindAt));
        // An icon, like the clear button beside it: the date keeps its room in a narrow panel.
        var today = Ui.IconButton("\uE8D1", "Due today", () => due.Date = Day.TodayOffset(), 14)
            .Id("panel-today", "Set due date to today");
        repeat.Id("panel-repeat");
        clearDue = Ui.IconButton("", "No due date", () => due.Date = null, 10).Id("panel-clear-due");
        var copy = Ui.IconButton("", "Copy ID", () =>
        {
            if (Model.SelectedTask is not { } task) return;
            var package = new DataPackage();
            package.SetText(Model.Identifier(task));
            Clipboard.SetContent(package);
        }, 11).Id("panel-copy-id");

        var head = Ui.Column(6,
            Ui.Columns("*,auto", Ui.Row(6, breadcrumb, breadcrumbChevron, identifier), copy),
            Ui.Columns("*,auto", title, saveTitle));
        var properties = Ui.Column(6,
            Property("Status", "", status),
            Property("Type", "", kind),
            Property("Priority", "", priority),
            Property("Labels", "", labels),
            Property("Due date", "", Ui.Columns("*,auto,auto", due, today, clearDue)),
            Property("Repeat", "", repeat),
            remindRow,
            Property("Module", "", module),
            assigneeRow = Property("Assignee", "\uE77B", assignee),
            agentRow = Property("Agent", "\uE945", agent),
            Property("Parent", "", parent));
        var notesGroup = Ui.Column(6,
            Ui.Columns("*,auto,auto", notesHeading, attachImage, saveNotes),
            notes.Element,
            noteImages);
        var addAttachment = Ui.IconButton("\uE710", "Attach File… (Ctrl+Shift+A)", AttachFilesAsync, 11).Id("panel-add-attachment");
        var attachmentsGroup = Ui.Column(6,
            Ui.Columns("*,auto", Ui.Row(6, attachmentsHeading, attachmentsCount), addAttachment),
            attachments);
        attachmentsCard = Group(attachmentsGroup).Id("panel-attachments", "Attachments");
        attachmentsCard.AllowDrop = true;
        attachmentsCard.DragOver += OnAttachmentsDragOver;
        attachmentsCard.DragLeave += (_, _) => attachmentsCard.BorderBrush = Ui.CardStroke;
        attachmentsCard.Drop += OnAttachmentsDrop;
        var addLink = Ui.IconButton("", "Add Link… (Ctrl+L)", () =>
        {
            if (Model.SelectedTask is { } task) Model.TaskAddingLink = task;
        }, 11).Id("panel-add-link");
        var linksGroup = Ui.Column(6,
            Ui.Columns("*,auto", Ui.BodyStrong("Links"), addLink),
            links);
        outsideLinksCard = Group(Ui.Column(6, Ui.BodyStrong("Linked"), outsideLinks)).Id("panel-outside-links", "Linked outside Mugen");
        gitHubCard = Group(gitHub).Id("panel-github", "GitHub");
        // An issue being made or a sync shows at once; the rest comes with a reload.
        Model.GitHub.Changed += () =>
        {
            if (taskId is not null && Model.SelectedTask is { } task && task.Id == taskId) TaskGitHub.Render(shell, gitHubCard, gitHub, task);
        };
        clashesCard = Group(clashes).Id("panel-clashes", "Changed by two people");
        var subtasksGroup = Ui.Column(6,
            Ui.Columns("*,auto", Ui.BodyStrong("Subtasks"), subtasksSummary),
            subtasks,
            newSubtask,
            steps);
        var details = Ui.Column(10, clashesCard, Group(head), Group(properties), gitHubCard, Group(notesGroup), commentsCard, attachmentsCard, outsideLinksCard, Group(subtasksGroup), Group(linksGroup), Group(commit), Group(dates));
        details.Padding = new Thickness(0, 10, 0, 16);
        details.VerticalAlignment = VerticalAlignment.Top;
        detailsScroll.Content = details;
        details.SizeChanged += (_, _) => FitNotes();
        detailsScroll.SizeChanged += (_, _) => FitNotes();
        Grid.SetRow(detailsScroll, 1);
        Grid.SetRow(historyScroll, 1);
        root.Children.Add(detailsScroll);
        root.Children.Add(historyScroll);
        Grid.SetRow(runs.Element, 1);
        root.Children.Add(runs.Element);
        historyScroll.Id("panel-history", "Work item history");
        ShowTab();
    }

    /// The notes take the height the rest of the panel leaves, down to its bottom. With less room than
    /// their own smallest height, they keep that and the panel scrolls.
    private void FitNotes()
    {
        if (detailsScroll.ActualHeight <= 0 || detailsScroll.Content is not FrameworkElement details || details.ActualHeight <= 0) return;
        var height = Inspector.NotesHeight(notes.EditorHeight, details.ActualHeight, detailsScroll.ActualHeight);
        if (Math.Abs(height - notes.MinEditorHeight) >= 1) notes.MinEditorHeight = height;
    }

    private static Button SaveButton(Action save)
    {
        var button = new Button
        {
            Content = Ui.Icon("", 12),
            Padding = new Thickness(6),
            Visibility = Visibility.Collapsed,
            VerticalAlignment = VerticalAlignment.Top,
            Margin = new Thickness(6, 0, 0, 0),
            Style = (Style)Application.Current.Resources["AccentButtonStyle"],
        }.Tip("Save");
        button.Click += (_, _) => save();
        return button;
    }

    private static Border Group(UIElement content) => new()
    {
        Child = content,
        Padding = new Thickness(12),
        CornerRadius = new CornerRadius(8),
        Background = Ui.CardBackground,
        BorderBrush = Ui.CardStroke,
        BorderThickness = new Thickness(1),
    };

    private FrameworkElement Property(string name, string glyph, FrameworkElement control)
    {
        var icon = Ui.Icon(glyph, 13, Ui.TextSecondary);
        var label = Ui.Text(name, 13, null, Ui.TextSecondary);
        propertyIcons.Add(icon);
        propertyLabels.Add(label);
        return Ui.Columns("100,*", Ui.Row(6, icon, label), control);
    }

    private void ApplyTheme()
    {
        PopulateStaticChoices();
        breadcrumbChevron.Foreground = Ui.TextTertiary;
        notesHeading.Foreground = Ui.TextPrimary;
        attachmentsHeading.Foreground = Ui.TextPrimary;
        attachmentsCount.Foreground = Ui.TextSecondary;
        foreach (var icon in propertyIcons) icon.Foreground = Ui.TextSecondary;
        foreach (var label in propertyLabels) label.Foreground = Ui.TextSecondary;
    }

    private void PopulateStaticChoices()
    {
        kind.Items.Clear();
        foreach (var value in Names.Kinds) kind.Items.Add(new ComboBoxItem { Content = Ui.Row(8, Parts.KindIcon(value), Ui.Text(value.Title())), Tag = value });
        priority.Items.Clear();
        foreach (var value in Names.Priorities) priority.Items.Add(new ComboBoxItem { Content = Ui.Row(8, Parts.PriorityIcon(value), Ui.Text(value.Title())), Tag = value });
        renderedDark = Ui.IsDark;
    }

    private void ShowTab()
    {
        detailsScroll.Visibility = showsHistory || showsRuns ? Visibility.Collapsed : Visibility.Visible;
        runs.Element.Visibility = showsRuns ? Visibility.Visible : Visibility.Collapsed;
        historyScroll.Visibility = showsHistory ? Visibility.Visible : Visibility.Collapsed;
        if (showsHistory && Model.SelectedTask is { } task) RenderHistory(HistoryFor(task));
    }

    /// Someone came from the Inbox to read a comment.
    private void ShowComments()
    {
        if (!Model.IsAskedForComments) return;
        Model.IsAskedForComments = false;
        tabs.SelectedItem = detailsTab;
        // Once everything above it has its height.
        shell.DispatcherQueue.TryEnqueue(Microsoft.UI.Dispatching.DispatcherQueuePriority.Low,
            () => commentsCard.StartBringIntoView(new BringIntoViewOptions { VerticalAlignmentRatio = 0, AnimationDesired = false }));
    }

    /// The Runs tab is there once an agent was started on the item.
    private void RenderRuns(TaskItem task)
    {
        var hasRuns = Model.Agents.Runs.Any(run => run.TaskId == task.Id);
        if (hasRuns && !tabs.Items.Contains(runsTab)) tabs.Items.Add(runsTab);
        if (!hasRuns && tabs.Items.Contains(runsTab))
        {
            if (tabs.SelectedItem == runsTab) tabs.SelectedItem = detailsTab;
            tabs.Items.Remove(runsTab);
        }
        if (Model.IsAskedForRuns)
        {
            Model.IsAskedForRuns = false;
            if (hasRuns) tabs.SelectedItem = runsTab;
        }
        runs.Render(task);
    }

    private IReadOnlyList<TaskChange> HistoryFor(TaskItem task)
    {
        var key = $"{task.Id}|{dataRevision}";
        if (key == cachedHistoryKey && cachedHistory is not null) return cachedHistory;
        cachedHistoryKey = key;
        cachedHistory = Model.History(task);
        return cachedHistory;
    }

    public void FlushPending()
    {
        if (taskId is not null) SaveText();
    }

    internal void FocusSubtask()
    {
        tabs.SelectedItem = detailsTab;
        newSubtask.Focus(FocusState.Programmatic);
        newSubtask.StartBringIntoView();
    }

    public void Render()
    {
        if (!Model.ShowsInspector || Model.SelectedTask is not { } task)
        {
            if (taskId is not null)
            {
                notes.DismissLink();
                SaveText();
            }
            root.Visibility = Visibility.Collapsed;
            taskId = null;
            lastRenderKey = null;
            lastNoteImagesKey = null;
            lastAttachmentsKey = null;
            noteImagesGeneration++;
            attachmentsGeneration++;
            cachedHistoryKey = null;
            cachedHistory = null;
            return;
        }
        root.Visibility = Visibility.Visible;
        RenderRuns(task);
        var isNew = task.Id != taskId;
        var renderKey = $"{task.Id}|{dataRevision}|{Ui.IsDark}|{showsHistory}";
        if (!isNew && renderKey == lastRenderKey)
        {
            ShowComments();
            return;
        }
        lastRenderKey = renderKey;
        if (isNew && taskId is not null)
        {
            notes.DismissLink();
            SaveText();
        }
        else if (isNew) notes.DismissLink();
        if (isNew) newSubtask.Text = "";
        taskId = task.Id;
        syncing = true;
        try
        {
            var themeChanged = renderedDark != Ui.IsDark;
            if (themeChanged) ApplyTheme();
            foreach (var group in ((StackPanel)detailsScroll.Content).Children.OfType<Border>())
            {
                group.Background = Ui.CardBackground;
                group.BorderBrush = Ui.CardStroke;
            }
            breadcrumb.Text = Model.ProjectOf(task)?.Name ?? "";
            breadcrumb.Foreground = Ui.TextSecondary;
            identifier.Text = Model.Identifier(task);
            identifier.Foreground = Ui.TextPrimary;
            if (isNew || (!TitleUnsaved() && title.FocusState == FocusState.Unfocused))
            {
                loadedTitle = task.Title;
                title.Text = task.Title;
            }
            if (isNew || (!NotesUnsaved() && !notes.IsFocused))
            {
                loadedNotes = task.Notes;
                notes.Text = task.Notes;
            }
            RenderNoteImages(notes.Text);
            if (themeChanged) notes.RefreshTheme();
            if (isNew) detailsScroll.ChangeView(null, 0, null, true);

            status.Items.Clear();
            foreach (var lane in Model.LanesFor(task.ProjectId))
            {
                var item = new ComboBoxItem { Content = Ui.Row(8, Parts.StatusIcon(lane.Status), Ui.Text(lane.Name)), Tag = lane };
                status.Items.Add(item);
                if (lane.Id == task.LaneId) status.SelectedItem = item;
            }
            kind.SelectedItem = kind.Items.OfType<ComboBoxItem>().FirstOrDefault(item => (TaskKind)item.Tag == task.Kind);
            priority.SelectedItem = priority.Items.OfType<ComboBoxItem>().FirstOrDefault(item => (Priority)item.Tag == task.Priority);
            module.Items.Clear();
            var none = new ComboBoxItem { Content = Ui.Text("None"), Tag = null };
            module.Items.Add(none);
            module.SelectedItem = none;
            string? selectedModuleName = null;
            foreach (var value in Model.ModulesFor(task.ProjectId))
            {
                var item = new ComboBoxItem { Content = Ui.Text(value.Name), Tag = value.Id };
                module.Items.Add(item);
                if (value.Id == task.ModuleId)
                {
                    module.SelectedItem = item;
                    selectedModuleName = value.Name;
                }
            }
            ToolTipService.SetToolTip(module, selectedModuleName ?? "No module");
            parent.Items.Clear();
            var noParent = new ComboBoxItem { Content = "None", Tag = null };
            parent.Items.Add(noParent);
            parent.SelectedItem = noParent;
            foreach (var candidate in Model.TasksFor(task.ProjectId).Where(t => t.Id != task.Id))
            {
                var item = new ComboBoxItem { Content = $"{Model.Identifier(candidate)} · {candidate.Title}", Tag = candidate.Id };
                parent.Items.Add(item);
                if (candidate.Id == task.ParentId) parent.SelectedItem = item;
            }
            // An archived parent stays the parent, so it's shown; others can't be picked.
            if (task.ParentId is not null && ReferenceEquals(parent.SelectedItem, noParent) && Model.ParentOf(task) is { } archivedParent)
            {
                var item = new ComboBoxItem { Content = $"{Model.Identifier(archivedParent)} · {archivedParent.Title} (archived)", Tag = archivedParent.Id };
                parent.Items.Add(item);
                parent.SelectedItem = item;
            }
            repeat.Content = task.RepeatRule ?? "Never";
            repeat.IsEnabled = task.Status != TaskStatus.Done;
            repeat.Flyout = Parts.RepeatMenu(Model.Store, task.RepeatRule, rule => Model.Save(task with { RepeatRule = rule }, task));
            due.Date = Day.Date(task.DueDate) is { } date ? new DateTimeOffset(date) : null;
            clearDue.Visibility = task.DueDate is null ? Visibility.Collapsed : Visibility.Visible;
            remindRow.Visibility = task.DueDate is null || task.Status == TaskStatus.Done ? Visibility.Collapsed : Visibility.Visible;
            var reminder = Model.ReminderOf(task.Id);
            remind.SelectedIndex = reminder is null ? 0 : reminder.DaysBefore + 1;
            remindAt.Time = TimeSpan.FromMinutes(reminder?.Minute ?? Reminder.Nine);
            remindAt.Visibility = reminder is null ? Visibility.Collapsed : Visibility.Visible;
            GitDialogs.RenderCommit(shell, commit, task);
            RenderLabels(task);
            RenderAssignee(task);
            RenderClashes(task);
            RenderAgent(task);
            comments.Render(task);
            RenderAttachments(task);
            RenderOutsideLinks(task);
            TaskGitHub.Render(shell, gitHubCard, gitHub, task);
            RenderLinks(task);
            RenderSubtasks(task);
            RenderSteps();
            var history = HistoryFor(task);
            RenderDates(task, history);
            UpdateSaveButtons();
            if (showsHistory) RenderHistory(history);
        }
        finally
        {
            syncing = false;
        }
        ShowComments();
    }

    /// A project with one person shows nothing about people until something is assigned.
    private void RenderAssignee(TaskItem task)
    {
        var people = Model.PeopleIn(task.ProjectId);
        assigneeRow.Visibility = people.Count > 1 || task.AssigneeId is not null ? Visibility.Visible : Visibility.Collapsed;
        assignee.Items.Clear();
        var noOne = new ComboBoxItem { Content = Ui.Text("No one", 14, null, Ui.TextSecondary) };
        assignee.Items.Add(noOne);
        assignee.SelectedItem = noOne;
        foreach (var member in people.OrderByDescending(member => member.IsMe))
        {
            var item = new ComboBoxItem
            {
                Content = Ui.Row(8, PersonParts.Picture(member, 18), Ui.Text(member.IsMe ? $"{member.Name} (you)" : member.Name)), Tag = member.Id,
            };
            AutomationProperties.SetName(item, member.Name);
            assignee.Items.Add(item);
            if (member.Id == task.AssigneeId) assignee.SelectedItem = item;
        }
    }

    private void RenderClashes(TaskItem task)
    {
        clashes.Children.Clear();
        foreach (var clash in Model.ClashesOf(task))
        {
            clashes.Children.Add(Ui.Columns("auto,*,auto", Ui.Icon(PersonParts.Glyph, 14, Ui.AccentText).Margin(0, 0, 8, 0),
                Ui.Text($"{clash.Who} changed the {clash.Field} too", 13, wrap: true).Id($"panel-clash-{clash.Field}"),
                Ui.Button("View Both", () => Model.SharingSheet = new SharingSheet.Both(task, clash)).Id("panel-view-both").Margin(8, 0, 0, 0)));
        }
        clashesCard.Visibility = clashes.Children.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    /// Who holds the item. Agents claim; here a person can only hand a held item back.
    private void RenderAgent(TaskItem task)
    {
        agent.Children.Clear();
        if (agentRow is not null) agentRow.Visibility = task.Agent.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
        if (task.Agent.Length == 0) return;
        var state = task.AgentSession == AgentSession.None ? "" : $" · {task.AgentSession.Title()}";
        agent.Children.Add(Ui.Text(task.Agent + state, 13, null, Ui.TextSecondary).Id("panel-agent"));
        if (task.AgentSession.Holds())
        {
            // The task this row was drawn for, not whatever is selected by the time of the click.
            agent.Children.Add(Ui.Button("Release", () => Model.ReleaseTask(task)).Tip($"Hand it back from {task.Agent} so another agent can claim it").Id("panel-release-agent"));
        }
    }

    private void RenderLabels(TaskItem task)
    {
        labels.Children.Clear();
        var taskLabels = Model.LabelsOf(task);
        if (taskLabels.Count == 0) labels.Children.Add(Ui.Text("None", 13, null, Ui.TextTertiary));
        foreach (var label in taskLabels) labels.Children.Add(Parts.LabelChip(label));
        var add = new Button { Content = Ui.Icon("", 10), Padding = new Thickness(6, 3, 6, 3) }.Tip("Add or remove labels").Id("panel-labels");
        var menu = Ui.Menu();
        foreach (var label in Model.LabelsFor(task.ProjectId))
        {
            menu.Items.Add(Ui.Toggle(label.Name, task.LabelIds.Contains(label.Id), _ =>
            {
                if (Model.SelectedTask is { } current) Model.ToggleLabel(label, current);
            }));
        }
        if (menu.Items.Count > 0) menu.Items.Add(Ui.Separator());
        menu.Items.Add(Ui.Item("Manage Labels…", () => Model.ProjectBeingEdited = Model.ProjectOf(task), ""));
        add.Flyout = menu;
        labels.Children.Add(add);
    }

    /// A chip for each outside item a connector tied this one to. Only its connector changes these.
    private void RenderOutsideLinks(TaskItem task)
    {
        outsideLinks.Children.Clear();
        var items = Model.OutsideLinksFor(task.Id);
        outsideLinksCard.Visibility = items.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
        foreach (var link in items)
        {
            var address = link.WebAddress;
            var name = $"{link.Connector} {link.OutsideId}";
            var chip = new Button
            {
                Content = Ui.Row(6, Ui.Icon(address is null ? "\uE71B" : "\uE8A7", 11, Ui.TextSecondary), Ui.Text(name, 12)),
                Padding = new Thickness(8, 3, 8, 3),
            }.Id($"outside-link-{link.Connector}", name);
            chip.Tip(address is null ? $"Linked by {link.Connector}. Click to copy its ID." : link.Url);
            // A disabled button takes no right-click, so one without an address stays on and copies its ID.
            chip.Click += (_, _) =>
            {
                if (address is null) CopyText(link.OutsideId);
                else _ = Launcher.LaunchUriAsync(address);
            };
            chip.ContextFlyout = Ui.Menu(
                Ui.Item($"Copy {link.OutsideId}", () => CopyText(link.OutsideId), "\uE8C8", "outside-link-copy-id"),
                link.Url.Length > 0 ? Ui.Item("Copy Link", () => CopyText(link.Url), "\uE71B", "outside-link-copy-url") : null);
            outsideLinks.Children.Add(chip);
        }
    }

    private static void CopyText(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
    }

    private void RenderLinks(TaskItem task)
    {
        links.Children.Clear();
        var items = Model.LinksFor(task.Id);
        if (items.Count == 0)
        {
            links.Children.Add(Ui.Text("No links yet", 12, null, Ui.TextTertiary));
            return;
        }
        foreach (var link in items)
        {
            var outgoing = link.SourceItem == task.Id;
            var badge = (link.Kind, outgoing) switch
            {
                (LinkKind.Blocks, true) => "Blocks",
                (LinkKind.Blocks, false) => "Blocked by",
                (LinkKind.Relates, _) => "Relates to",
                _ => "Evidence",
            };
            var otherId = outgoing ? link.TargetItem : link.SourceItem;
            var targetTask = link.Kind == LinkKind.Evidence || string.IsNullOrEmpty(otherId)
                ? null
                : Model.FindTaskById(otherId);
            var labelText = link.Kind == LinkKind.Evidence
                ? link.TargetRef ?? ""
                : targetTask is not null
                    ? $"{Model.Identifier(targetTask)} · {targetTask.Title}"
                    : otherId ?? "";
            var targetRef = link.TargetRef;

            var openBtn = new Button
            {
                Content = Ui.Column(2,
                    Ui.Caption(badge),
                    Ui.Text(labelText, 12, null, link.Kind == LinkKind.Blocks && !outgoing ? Ui.Critical : Ui.TextPrimary)),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Left,
                Background = Ui.Transparent,
                BorderBrush = Ui.Transparent,
                Padding = new Thickness(4, 2, 4, 2),
            };
            openBtn.Click += (_, _) =>
            {
                if (targetTask is not null) Model.Open(targetTask);
                else if (!string.IsNullOrWhiteSpace(targetRef)
                    && Uri.TryCreate(targetRef, UriKind.Absolute, out var uri)
                    && (uri.Scheme == Uri.UriSchemeHttp || uri.Scheme == Uri.UriSchemeHttps))
                {
                    _ = Launcher.LaunchUriAsync(uri);
                }
            };
            var linkId = link.Id;
            var remove = Ui.IconButton("", "Remove link", () => Model.DeleteItemLink(linkId), 10);
            links.Children.Add(Ui.Columns("*,auto", openBtn, remove));
        }
    }

    private void RenderSubtasks(TaskItem task)
    {
        subtasks.Children.Clear();
        var children = Model.SubtasksOf(task);
        var doneCount = children.Count(c => c.Status == TaskStatus.Done);
        subtasksSummary.Text = children.Count == 0 ? "" : $"{doneCount} of {children.Count} done";
        foreach (var child in children)
        {
            var captured = child;
            var row = new Button
            {
                Content = Ui.Row(6,
                    Parts.StatusIcon(child.Status, 12),
                    Ui.Text(Model.Identifier(child), 11, FontWeights.Medium, Ui.TextSecondary),
                    Ui.Text(child.Title, 12, null, child.Status == TaskStatus.Done ? Ui.TextSecondary : Ui.TextPrimary)),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Left,
                Background = Ui.Transparent,
                BorderBrush = Ui.Transparent,
                Padding = new Thickness(4, 2, 4, 2),
            }.Id($"panel-subtask-{Model.Identifier(child)}", $"{Model.Identifier(child)} {child.Title}");
            row.Click += (_, _) => Model.Open(captured);
            subtasks.Children.Add(row);
        }
    }

    /// The open checklist lines of the notes as they are in the field, saved or not.
    private void RenderSteps()
    {
        var found = Model.OpenSteps(notes.Text);
        steps.Visibility = found.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
        steps.Flyout = Ui.Menu(found.Select((step, index) => (MenuFlyoutItemBase)Ui.Item(
            step.Text.Length > 60 ? step.Text[..59] + "…" : step.Text, () => MakeSubtask(step), null, $"step-{index + 1}")).ToArray());
    }

    private void MakeSubtask(ChecklistStep step)
    {
        // The line is taken out of what is saved, so typing goes there first.
        SaveText();
        if (Model.SelectedTask is not { } task || !Model.MakeSubtask(task, step)) return;
        if (Model.Tasks.FirstOrDefault(item => item.Id == task.Id) is not { } now) return;
        syncing = true;
        try
        {
            loadedNotes = now.Notes;
            notes.Text = now.Notes;
        }
        finally
        {
            syncing = false;
        }
        UpdateSaveButtons();
        RenderSteps();
    }

    private void RenderDates(TaskItem task, IReadOnlyList<TaskChange> history)
    {
        dates.Children.Clear();
        void Line(string name, long millis) =>
            dates.Children.Add(Ui.Columns("96,*", Ui.Caption(name), Ui.Text(Day.Timestamp(millis), 12, null, Ui.TextSecondary)));
        Line("Created", task.CreatedAt);
        if (history.Count > 0 && history[^1].At > task.CreatedAt) Line("Updated", history.Max(change => change.At));
        if (task.CompletedAt is { } completed) Line("Completed", completed);
    }

    private void RenderHistory(TaskItem task) => RenderHistory(Model.History(task));

    private void RenderHistory(IReadOnlyList<TaskChange> changes)
    {
        if (changes.Count == 0)
        {
            historyScroll.Content = Ui.Unavailable("", "No Changes Yet", "Edits to this work item show here.").Margin(0, 60, 0, 0);
            return;
        }
        var column = Ui.Column(8);
        column.Padding = new Thickness(0, 10, 0, 16);
        var revertible = TaskChange.Revertible(changes);
        foreach (var change in changes.OrderByDescending(change => change.At).ThenByDescending(change => change.Seq))
        {
            var heading = change.Field == "created" ? "Created" : char.ToUpperInvariant(change.Field[0]) + change.Field[1..];
            var who = change.Who.Length > 0 ? change.Who : change.Actor;
            var actor = string.IsNullOrWhiteSpace(who) ? "" : $"{who} · ";
            var headerRight = Ui.Row(4);
            headerRight.VerticalAlignment = VerticalAlignment.Center;
            Button? revert = null;
            if (revertible.Contains(change.Seq))
            {
                var entry = change;
                var tip = entry.Field == "deleted" ? "Bring this work item back" : "Revert the change";
                var alwaysVisible = entry.Field == "deleted";
                revert = Ui.IconButton("\uE7A7", tip, () => Model.RestoreChange(entry), 11)
                    .Id($"history-revert-{entry.Seq}", tip);
                revert.Width = 22;
                revert.Height = 18;
                revert.MinWidth = 0;
                revert.MinHeight = 0;
                revert.Padding = new Thickness(0);
                revert.CornerRadius = new CornerRadius(9);
                revert.Opacity = alwaysVisible ? 1 : 0;
                revert.IsHitTestVisible = alwaysVisible;
                headerRight.Children.Add(revert);
            }
            headerRight.Children.Add(Ui.Caption($"{actor}{Day.Relative(change.At)}")
                .Tip(Day.Timestamp(change.At))
                .Align(vertical: VerticalAlignment.Center));

            var body = Ui.Column(4, Ui.Columns("*,auto",
                Ui.Text(heading, 13, FontWeights.SemiBold).Align(vertical: VerticalAlignment.Center),
                headerRight));
            if (change.Field == "created")
            {
                body.Children.Add(Ui.Caption($"In {change.NewValue}"));
            }
            else if (change.Field is not ("archived" or "restored"))
            {
                body.Children.Add(Value(change.OldValue, change.Field, isOld: true));
                body.Children.Add(Ui.Row(6, Ui.Icon("", 11, Ui.TextTertiary), Value(change.NewValue, change.Field, isOld: false)));
            }
            if (change.OutcomeText is { } outcome)
                body.Children.Add(Ui.Caption(outcome, change.Outcome == "refused" ? Ui.Critical : Ui.TextSecondary).Id($"history-outcome-{change.Seq}", outcome));
            var card = Group(Ui.Columns("auto,*", Ui.Icon(Names.HistoryGlyph(change.Field), 14, Ui.TextSecondary).Margin(0, 2, 10, 0).Align(vertical: VerticalAlignment.Top), body));
            if (revert is not null && change.Field != "deleted")
            {
                var hovering = false;
                void SyncRevert()
                {
                    var show = hovering || revert.FocusState != FocusState.Unfocused;
                    revert.Opacity = show ? 1 : 0;
                    revert.IsHitTestVisible = show;
                }
                card.PointerEntered += (_, _) => { hovering = true; SyncRevert(); };
                card.PointerExited += (_, _) => { hovering = false; SyncRevert(); };
                revert.GotFocus += (_, _) => SyncRevert();
                revert.LostFocus += (_, _) => SyncRevert();
            }
            column.Children.Add(card);
        }
        historyScroll.Content = column;
    }

    private static TextBlock Value(string text, string field, bool isOld)
    {
        var block = Ui.Text(text.Length == 0 ? "None" : text, 13, null, isOld ? Ui.TextTertiary : Ui.TextPrimary, wrap: true);
        block.MaxLines = field == "notes" ? 4 : 2;
        if (isOld) block.TextDecorations = Windows.UI.Text.TextDecorations.Strikethrough;
        return block;
    }


    private bool TitleUnsaved() => title.Text != loadedTitle;
    private bool NotesUnsaved() => notes.Text != loadedNotes;

    private void TextEdited()
    {
        if (syncing || Model.SelectedTask is null) return;
        UpdateSaveButtons();
        pause.Stop();
        pause.Start();
    }

    private void UpdateSaveButtons()
    {
        saveTitle.Visibility = TitleUnsaved() ? Visibility.Visible : Visibility.Collapsed;
        saveNotes.Visibility = NotesUnsaved() ? Visibility.Visible : Visibility.Collapsed;
    }

    private void SaveText()
    {
        pause.Stop();
        if (syncing || taskId is null) return;
        var task = Model.Tasks.FirstOrDefault(item => item.Id == taskId);
        if (task is null) return;
        var titleDirty = TitleUnsaved();
        var notesDirty = NotesUnsaved();
        if (!titleDirty && !notesDirty)
        {
            syncing = true;
            try
            {
                if (title.FocusState == FocusState.Unfocused && task.Title != loadedTitle)
                {
                    loadedTitle = task.Title;
                    title.Text = task.Title;
                }
                if (!notes.IsFocused && task.Notes != loadedNotes)
                {
                    loadedNotes = task.Notes;
                    notes.Text = task.Notes;
                }
            }
            finally
            {
                syncing = false;
            }
            return;
        }
        var edited = task;
        var savedTitle = false;
        if (titleDirty)
        {
            var newTitle = title.Text.Trim();
            if (newTitle.Length > 0)
            {
                edited = edited with { Title = newTitle };
                savedTitle = true;
            }
            else if (title.FocusState == FocusState.Unfocused)
            {
                syncing = true;
                try { title.Text = task.Title; }
                finally { syncing = false; }
                loadedTitle = task.Title;
            }
        }
        if (notesDirty) edited = edited with { Notes = notes.Text };
        if (!edited.Same(task)) Model.Save(edited, task);
        if (Model.Tasks.FirstOrDefault(item => item.Id == taskId) is { } current)
        {
            if (savedTitle && current.Title == edited.Title) loadedTitle = title.Text;
            if (notesDirty && current.Notes == edited.Notes) loadedNotes = current.Notes;
        }
        UpdateSaveButtons();
        RenderNoteImages(notes.Text);
        RenderSteps();
    }

    internal async void AttachImageAsync()
    {
        if (Model.SelectedTask is not { } task) return;
        var taskId = task.Id;
        try
        {
            var picker = new FileOpenPicker { SuggestedStartLocation = PickerLocationId.PicturesLibrary };
            WinRT.Interop.InitializeWithWindow.Initialize(picker, shell.Handle);
            foreach (var ext in NoteImages.SupportedExtensions) picker.FileTypeFilter.Add(ext);
            var file = await picker.PickSingleFileAsync();
            if (file is null || Model.SelectedTask?.Id != taskId) return;
            var local = await PickerPath.LocalAsync(file);
            if (local is null)
            {
                Model.ErrorMessage = "Could not read the selected image.";
                return;
            }
            try
            {
                var added = Model.AddAttachment(taskId, local.Value.Path, file.Name);
                if (added is null || this.taskId != taskId) return;
                var snippet = NoteImages.MarkdownSnippet(added.Filename, added.StorageKey);
                var current = notes.Text;
                notes.Text = string.IsNullOrWhiteSpace(current) ? snippet : $"{current.TrimEnd()}\n\n{snippet}";
                SaveText();
                RenderNoteImages(notes.Text);
            }
            finally
            {
                PickerPath.DeleteTemporary(local.Value.Path, local.Value.Temporary);
            }
        }
        catch (Exception ex)
        {
            Model.ErrorMessage = $"Could not attach image: {ex.Message}";
        }
    }

    internal async void AttachFilesAsync()
    {
        if (Model.SelectedTask is not { } task) return;
        var taskId = task.Id;
        try
        {
            var picker = new FileOpenPicker { SuggestedStartLocation = PickerLocationId.DocumentsLibrary };
            picker.FileTypeFilter.Add("*");
            WinRT.Interop.InitializeWithWindow.Initialize(picker, shell.Handle);
            var files = await picker.PickMultipleFilesAsync();
            if (files is null || files.Count == 0) return;
            var copies = new List<(string Path, string? Filename, bool Temporary)>();
            try
            {
                foreach (var file in files)
                {
                    var local = await PickerPath.LocalAsync(file);
                    if (local is null) continue;
                    copies.Add((local.Value.Path, file.Name, local.Value.Temporary));
                }
                if (copies.Count == 0)
                {
                    Model.ErrorMessage = "Could not read the selected files.";
                    return;
                }
                Model.AddAttachments(taskId, copies.Select(item => (item.Path, item.Filename)));
            }
            finally
            {
                foreach (var copy in copies) PickerPath.DeleteTemporary(copy.Path, copy.Temporary);
            }
        }
        catch (Exception ex)
        {
            Model.ErrorMessage = $"Could not attach files: {ex.Message}";
        }
    }

    private void OnAttachmentsDragOver(object sender, DragEventArgs e)
    {
        if (Model.SelectedTask is not null && e.DataView.Contains(StandardDataFormats.StorageItems))
        {
            e.AcceptedOperation = DataPackageOperation.Copy;
            if (e.DragUIOverride is not null) e.DragUIOverride.Caption = "Attach";
            attachmentsCard.BorderBrush = Ui.Accent;
        }
        else
        {
            e.AcceptedOperation = DataPackageOperation.None;
        }
    }

    private async void OnAttachmentsDrop(object sender, DragEventArgs e)
    {
        attachmentsCard.BorderBrush = Ui.CardStroke;
        if (Model.SelectedTask is not { } task) return;
        if (!e.DataView.Contains(StandardDataFormats.StorageItems)) return;
        var taskId = task.Id;
        try
        {
            var items = await e.DataView.GetStorageItemsAsync();
            var files = items.OfType<StorageFile>().ToList();
            if (files.Count == 0)
            {
                if (items.Count > 0) Model.ErrorMessage = "Only regular files can be attached.";
                return;
            }
            var copies = new List<(string Path, string? Filename, bool Temporary)>();
            try
            {
                foreach (var file in files)
                {
                    var local = await PickerPath.LocalAsync(file);
                    if (local is null) continue;
                    copies.Add((local.Value.Path, file.Name, local.Value.Temporary));
                }
                if (copies.Count == 0)
                {
                    Model.ErrorMessage = "Only regular files can be attached.";
                    return;
                }
                Model.AddAttachments(taskId, copies.Select(item => (item.Path, item.Filename)));
            }
            finally
            {
                foreach (var copy in copies) PickerPath.DeleteTemporary(copy.Path, copy.Temporary);
            }
        }
        catch (Exception ex)
        {
            Model.ErrorMessage = $"Could not attach dropped files: {ex.Message}";
        }
    }

    private void RenderAttachments(TaskItem task)
    {
        var items = Model.AttachmentsFor(task.Id);
        var notes = Model.AttachmentNotesFor(task.Id);
        var resolved = items.Select(item =>
        {
            var path = Model.AttachmentPath(item.Id);
            var safe = NoteImages.IsSafeExistingFile(path);
            return (Attachment: item, Path: path, Exists: safe, Said: notes.GetValueOrDefault(item.Id) ?? new AttachmentNote());
        }).ToList();
        var key = $"{task.Id}|{Ui.IsDark}|" + string.Join('|', resolved.Select(entry =>
        {
            long ticks = 0;
            if (entry.Exists && entry.Path is not null)
            {
                try { ticks = new FileInfo(entry.Path).LastWriteTimeUtc.Ticks; }
                catch (IOException) { }
            }
            return $"{entry.Attachment.Id}\0{entry.Attachment.Filename}\0{entry.Attachment.SizeBytes}\0{entry.Path}\0{entry.Exists}\0{ticks}\0{entry.Said}";
        }));
        if (key == lastAttachmentsKey) return;
        lastAttachmentsKey = key;
        var generation = ++attachmentsGeneration;

        attachmentsCount.Text = items.Count > 0 ? items.Count.ToString(CultureInfo.InvariantCulture) : "";
        attachmentsCount.Foreground = Ui.TextSecondary;
        attachmentsCount.Visibility = items.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        attachments.Children.Clear();

        if (resolved.Count == 0)
        {
            var empty = new Border
            {
                CornerRadius = new CornerRadius(6),
                BorderBrush = Ui.CardStroke,
                BorderThickness = new Thickness(1),
                Background = Ui.CardBackgroundSecondary,
                Padding = new Thickness(10, 8, 10, 8),
                Child = Ui.Row(6,
                    Ui.Icon("\uE723", 12, Ui.TextTertiary),
                    Ui.Text("Drop files here or click + to attach", 12, null, Ui.TextTertiary)),
            }.Id("panel-attachments-empty", "Drop files here or click + to attach");
            attachments.Children.Add(empty);
            return;
        }

        foreach (var (item, path, exists, said) in resolved)
        {
            var missing = !exists || path is null;
            // One that is on its way isn't lost.
            var lost = missing && said.Note.Length == 0;
            var isImage = NoteImages.IsPreviewableImage(item.Filename, item.StorageKey);
            var thumbBox = new Border
            {
                Width = 32,
                Height = 32,
                CornerRadius = new CornerRadius(5),
                Background = Ui.CardBackgroundSecondary,
                BorderBrush = Ui.Divider,
                BorderThickness = new Thickness(1),
                Child = Ui.Icon(lost ? "\uE7BA" : missing ? "\uE823" : isImage ? "\uEB9F" : "\uE8A5", 14, lost ? Ui.Critical : Ui.TextSecondary).Center(),
                VerticalAlignment = VerticalAlignment.Center,
            };

            var sizeText = NoteImages.FormatFileSize(item.SizeBytes);
            var nameText = Ui.Text(item.Filename, 12.5, FontWeights.Medium, lost ? Ui.Critical : Ui.TextPrimary)
                .Tip(lost ? $"{item.Filename} — Missing file" : item.Filename);
            var subText = Ui.Text(lost ? $"Missing file · {sizeText}" : sizeText, 11.5, null, lost ? Ui.Critical : Ui.TextSecondary);
            var noteText = Ui.Text(said.Note, 11.5, null, Ui.TextSecondary).Id($"panel-attachment-note-{item.Id}");
            noteText.TextWrapping = TextWrapping.Wrap;
            noteText.Visibility = said.Note.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
            var meta = Ui.Column(1, nameText, subText, noteText).Margin(8, 0, 6, 0).Align(vertical: VerticalAlignment.Center);

            var targetPath = path;
            var attachmentId = item.Id;
            var openBtn = CompactIconButton("\uE8A7", lost ? "File is missing" : missing || !said.Opens ? said.Note : "Open", () =>
            {
                if (targetPath is not null) OpenAttachmentAsync(targetPath);
            }, 11);
            openBtn.IsEnabled = !missing && said.Opens;

            var revealBtn = CompactIconButton("\uE8B7", lost ? "File is missing" : missing ? said.Note : "Reveal in Explorer", () =>
            {
                if (targetPath is not null) RevealInExplorer(targetPath);
            }, 11);
            revealBtn.IsEnabled = !missing;

            var removeBtn = CompactIconButton("\uE711", "Remove attachment", () => Model.RemoveAttachment(attachmentId), 10);

            var actions = Ui.Row(0, openBtn, revealBtn, removeBtn).Align(vertical: VerticalAlignment.Center);
            var row = new Border
            {
                CornerRadius = new CornerRadius(6),
                BorderBrush = Ui.CardStroke,
                BorderThickness = new Thickness(1),
                Background = Ui.CardBackgroundSecondary,
                Padding = new Thickness(6, 5, 4, 5),
                Child = Ui.Columns("auto,*,auto", thumbBox, meta, actions),
            }.Id($"panel-attachment-{item.Id}", lost ? $"{item.Filename}, missing file" : item.Filename);
            attachments.Children.Add(row);

            if (!missing && isImage && targetPath is not null)
            {
                _ = LoadThumbnailAsync(thumbBox, targetPath, generation);
            }
        }
    }

    private static Button CompactIconButton(string glyph, string tip, Action click, double size)
    {
        var button = Ui.IconButton(glyph, tip, click, size);
        button.Padding = new Thickness(6, 4, 6, 4);
        return button;
    }

    private void RenderNoteImages(string markdown)
    {
        // MarkdownEditor preview already draws local attachment images in place.
        if (lastNoteImagesKey == markdown && noteImages.Visibility == Visibility.Collapsed) return;
        lastNoteImagesKey = markdown;
        noteImages.Children.Clear();
        noteImages.Visibility = Visibility.Collapsed;
    }

    private async Task LoadThumbnailAsync(Border thumbBox, string fullPath, int generation)
    {
        var bitmap = await LoadImageFromFileAsync(fullPath, decodePixelHeight: 64);
        if (bitmap is null || generation != attachmentsGeneration) return;
        thumbBox.Child = new Image
        {
            Source = bitmap,
            Width = 32,
            Height = 32,
            Stretch = Stretch.UniformToFill,
        };
    }

    private async Task LoadInlineImageAsync(Image image, Border frame, string fullPath, int generation)
    {
        var bitmap = await LoadImageFromFileAsync(fullPath);
        if (bitmap is null || generation != noteImagesGeneration) return;
        image.Source = bitmap;
        frame.Visibility = Visibility.Visible;
        noteImages.Visibility = Visibility.Visible;
    }

    private static async Task<BitmapImage?> LoadImageFromFileAsync(string fullPath, int? decodePixelHeight = null)
    {
        try
        {
            if (!NoteImages.IsSafeExistingFile(fullPath)) return null;
            var info = new FileInfo(fullPath);
            if (info.Length <= 0 || info.Length > MaxPreviewImageBytes) return null;
            var bytes = await File.ReadAllBytesAsync(fullPath);
            using var stream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
            {
                writer.WriteBytes(bytes);
                await writer.StoreAsync();
                await writer.FlushAsync();
                writer.DetachStream();
            }
            stream.Seek(0);
            var bitmap = new BitmapImage();
            if (decodePixelHeight is { } height) bitmap.DecodePixelHeight = height;
            await bitmap.SetSourceAsync(stream);
            return bitmap;
        }
        catch
        {
            return null;
        }
    }

    private async void OpenAttachmentAsync(string fullPath)
    {
        try
        {
            if (!NoteImages.IsSafeExistingFile(fullPath))
            {
                Model.ErrorMessage = "This attachment file is missing.";
                return;
            }
            var file = await StorageFile.GetFileFromPathAsync(fullPath);
            var launched = await Launcher.LaunchFileAsync(file);
            if (!launched) Model.ErrorMessage = "Could not open this attachment.";
        }
        catch (Exception ex)
        {
            Model.ErrorMessage = $"Could not open attachment: {ex.Message}";
        }
    }

    private void RevealInExplorer(string fullPath)
    {
        try
        {
            if (!NoteImages.IsSafeExistingFile(fullPath))
            {
                Model.ErrorMessage = "This attachment file is missing.";
                return;
            }
            Process.Start(new ProcessStartInfo("explorer.exe")
            {
                Arguments = $"/select,\"{fullPath}\"",
                UseShellExecute = false,
            });
        }
        catch (Exception ex)
        {
            Model.ErrorMessage = $"Could not reveal attachment: {ex.Message}";
        }
    }
}
