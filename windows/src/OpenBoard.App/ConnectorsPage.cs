using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;
using Windows.System;

namespace OpenBoard.App;

/// Settings › Connectors: each installed connector as a row that opens to its settings, how it runs,
/// Validate, its actions, Run Now, the log, Reset, and Remove. Add Connector… shows what one asks for
/// before adding it.
internal sealed partial class ConnectorsPage : UserControl
{
    private readonly MainWindow shell;
    private readonly Window owner;
    private readonly HashSet<string> expanded;
    private readonly string? revealed;
    private readonly StackPanel column = Ui.Column(8);
    private readonly Dictionary<string, ConnectorRow> rows = new(StringComparer.Ordinal);
    private bool isAsking;

    /// `expanded` is the window's, so rows stay open when the page is drawn again; `revealed` is the
    /// search result to point out.
    public ConnectorsPage(MainWindow shell, Window owner, HashSet<string> expanded, string? revealed)
    {
        this.shell = shell;
        this.owner = owner;
        this.expanded = expanded;
        this.revealed = revealed;
        if (SettingEntry.ConnectorOf(revealed) is { } found) expanded.Add(found);
        IsTabStop = false;
        Content = column;
        // Another program may have added one since.
        Connectors.Reload();
        Build();
        Loaded += (_, _) => Connectors.Changed += Sync;
        Unloaded += (_, _) => Connectors.Changed -= Sync;
    }

    private ConnectorsModel Connectors => shell.Model.Connectors;

    /// Saves what is still being typed; the window calls it before it closes.
    public void Commit()
    {
        foreach (var row in rows.Values.ToList()) row.Commit();
    }

    private void Sync()
    {
        if (!Connectors.All.Select(connector => connector.Id).SequenceEqual(rows.Keys))
        {
            Build();
            return;
        }
        foreach (var connector in Connectors.All) rows[connector.Id].Update(connector);
    }

    private void Build()
    {
        rows.Clear();
        column.Children.Clear();
        var add = Ui.Button("Add Connector…", () => _ = Add(), accent: Connectors.All.Count == 0).Id("connector-add");
        if (Connectors.All.Count == 0)
        {
            column.Children.Add(Ui.Unavailable("\uE71B", "No Connectors",
                "Connectors keep Mugen in step with your other devices and the services you use. Add one from its folder.",
                add).Margin(0, 48, 0, 0));
            return;
        }
        foreach (var connector in Connectors.All)
        {
            var row = rows[connector.Id] = new ConnectorRow(shell, owner, connector, expanded, revealed, Ask);
            column.Children.Add(row);
        }
        var runAll = Ui.Button("Run All", Connectors.RunAll).Id("connector-run-all");
        runAll.IsEnabled = Connectors.RunsHere;
        var note = Connectors.RunsHere ? null : Ui.Caption("“mugen connector serve” runs them now.");
        column.Children.Add(Ui.Columns("*,auto,auto", note, runAll, add.Margin(8, 0, 0, 0)).Margin(0, 8, 0, 0));
        column.Children.Add(Ui.Text("A connector is a program in a folder, with a connector.json that says what it asks for. "
            + "It runs as you, with only the permissions you agreed to.", 12, null, Ui.TextSecondary, wrap: true).Margin(2, 6, 0, 0));
    }

    private async Task Add()
    {
        if (await ConnectorPicker.Pick(shell, owner, folder: true) is not { } folder) return;
        if (Connectors.Inspect(folder) is not { } proposal) return;
        var isUpdate = proposal.InstalledVersion is not null;
        var permissions = Ui.Column(6);
        foreach (var permission in proposal.Permissions)
        {
            permissions.Children.Add(Ui.Columns("auto,*,auto",
                Ui.Icon(permission.IsNew ? "\uE710" : "\uE73E", 12, permission.IsNew ? Ui.AccentText : Ui.TextSecondary).Margin(0, 0, 10, 0),
                Ui.Text(permission.Means, 14, wrap: true),
                permission.IsNew && isUpdate ? Ui.Text("New", 12, FontWeights.SemiBold, Ui.AccentText).Margin(8, 0, 0, 0) : null));
        }
        var dialog = new ContentDialog
        {
            Title = isUpdate ? $"Update {proposal.Name}?" : $"Add {proposal.Name}?",
            Content = Ui.Column(12,
                Ui.Caption(proposal.Byline),
                Ui.Text(isUpdate ? "It keeps its settings. It will be able to:" : "It will be able to:"),
                permissions,
                Ui.Text("It runs as a program on this PC, as you. Add connectors only from people you trust.",
                    12, null, Ui.TextSecondary, wrap: true)),
            PrimaryButtonText = isUpdate ? "Update" : "Add Connector",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        }.Id("connector-add-dialog");
        if (await Ask(dialog) != ContentDialogResult.Primary) return;
        expanded.Add(proposal.Id);
        Connectors.Add(folder, proposal);
    }

    /// Shows a dialog over this window; one at a time.
    private async Task<ContentDialogResult> Ask(ContentDialog dialog)
    {
        if (isAsking || XamlRoot is null) return ContentDialogResult.None;
        isAsking = true;
        dialog.XamlRoot = XamlRoot;
        dialog.RequestedTheme = ActualTheme;
        dialog.Style ??= (Style)Application.Current.Resources["DefaultContentDialogStyle"];
        try { return await dialog.ShowAsync(); }
        // The window closed under it.
        catch (Exception error) when (error is InvalidOperationException or System.Runtime.InteropServices.COMException)
        {
            return ContentDialogResult.None;
        }
        finally { isAsking = false; }
    }
}

/// One connector: its name, how it's doing, and a switch; open, its settings and buttons.
internal sealed partial class ConnectorRow : UserControl
{
    private readonly MainWindow shell;
    private readonly Func<ContentDialog, Task<ContentDialogResult>> ask;
    private readonly Window owner;
    private readonly string id;
    private ConnectorInfo connector;
    private readonly TextBlock name = Ui.Text("", 14, FontWeights.SemiBold);
    private readonly TextBlock version = Ui.Text("", 12, null, Ui.TextSecondary);
    private readonly TextBlock summary = Ui.Text("", 12, null, Ui.TextSecondary);
    private readonly TextBlock switchRefused = Ui.Text("", 12, null, Ui.Critical, wrap: true);
    private readonly Microsoft.UI.Xaml.Shapes.Ellipse dot = Ui.Dot(((Microsoft.UI.Xaml.Media.SolidColorBrush)Ui.Caution).Color, 7);
    private readonly ProgressBar progress = new() { Width = 90, VerticalAlignment = VerticalAlignment.Center, Maximum = 1 };
    private readonly ToggleSwitch power = new() { OnContent = "", OffContent = "", MinWidth = 0 };
    private readonly Dictionary<string, ConnectorFieldRow> fields = new(StringComparer.Ordinal);
    private readonly TextBlock projects = Ui.Text("", 13, null, Ui.TextSecondary, wrap: true);
    private readonly ContentControl schedule = Stretched();
    private readonly ContentControl question = Stretched();
    private readonly InfoBar answer = new() { IsOpen = false, IsClosable = true };
    private readonly ContentControl buttons = Stretched();
    private string drawnSchedule = "", drawnQuestion = "", drawnButtons = "";
    private bool isUpdating;
    private bool isCustomPace;

    public ConnectorRow(MainWindow shell, Window owner, ConnectorInfo connector, HashSet<string> expanded, string? revealed,
        Func<ContentDialog, Task<ContentDialogResult>> ask)
    {
        this.shell = shell;
        this.owner = owner;
        this.ask = ask;
        this.connector = connector;
        id = connector.Id;
        IsTabStop = false;
        power.Id($"connector-switch-{id}", $"Turn {connector.Name} on or off");
        power.Toggled += (_, _) =>
        {
            if (isUpdating) return;
            switchRefused.Text = Connectors.SetEnabled(id, power.IsOn) ?? "";
            // What it needs is in the open row.
            if (switchRefused.Text.Length > 0 && Content is Expander closed) closed.IsExpanded = true;
            Update(Connectors.Find(id) ?? this.connector);
        };
        answer.Id($"connector-answer-{id}");
        answer.Closed += (_, _) =>
        {
            if (!isUpdating) Connectors.Dismiss(id);
        };
        summary.Id($"connector-summary-{id}");
        var header = Ui.Columns("auto,*,auto",
            Ui.Icon("\uE71B", 18, Ui.AccentText).Margin(0, 0, 14, 0),
            Ui.Column(2, Ui.Row(8, name, version, dot.Tip("Needs a look")), Ui.Row(8, progress, summary)),
            power.Margin(12, 0, 0, 0)).Margin(0, 10, 0, 10);
        var body = Ui.Column(14, switchRefused);
        foreach (var field in connector.Settings)
        {
            var row = fields[field.Key] = new ConnectorFieldRow(shell, owner, id, field, null, connector.Value(field.Key));
            body.Children.Add(Highlighted(row, revealed == SettingEntry.ConnectorId(id, field.Key)));
        }
        body.Children.Add(schedule);
        if (connector.ProjectSettings.Count > 0) body.Children.Add(Labeled("Projects", projects));
        body.Children.Add(question);
        body.Children.Add(answer);
        body.Children.Add(buttons);
        var card = new Expander
        {
            Header = header,
            Content = body,
            IsExpanded = expanded.Contains(id),
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
        }.Id($"connector-{id}", connector.Name);
        if (revealed == SettingEntry.ConnectorId(id)) card.BorderBrush = Ui.Accent;
        card.Expanding += (_, _) => expanded.Add(id);
        card.Collapsed += (_, _) => expanded.Remove(id);
        Content = card;
        Update(connector);
    }

    private ConnectorsModel Connectors => shell.Model.Connectors;

    private static ContentControl Stretched() => new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch,
        IsTabStop = false,
        Visibility = Visibility.Collapsed,
    };

    private static Grid Labeled(string label, FrameworkElement content) =>
        Ui.Columns("170,*", Ui.Text(label, 14).Align(HorizontalAlignment.Left, VerticalAlignment.Top).Margin(0, 6, 16, 0),
            content.Align(HorizontalAlignment.Left, VerticalAlignment.Center));

    private static FrameworkElement Highlighted(FrameworkElement row, bool isRevealed)
    {
        if (!isRevealed) return row;
        var border = new Border
        {
            Child = row,
            Padding = new Thickness(8),
            Margin = new Thickness(-8),
            CornerRadius = new CornerRadius(4),
            Background = Ui.Solid(Ui.AccentColor with { A = 0x18 }),
        };
        border.Loaded += (_, _) => border.StartBringIntoView();
        return border;
    }

    public void Commit()
    {
        foreach (var field in fields.Values) field.Commit();
    }

    /// Takes how the connector is now, leaving what didn't change (and the focus) alone.
    public void Update(ConnectorInfo now)
    {
        isUpdating = true;
        connector = now;
        var work = Connectors.WorkingOn(id);
        var given = Connectors.Answer(id);
        name.Text = now.Name;
        version.Text = now.Version;
        dot.Visibility = now.Attention.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        summary.Text = work switch
        {
            ConnectorsModel.Validating => "Validating…",
            "reset" => "Resetting…",
            "remove" => "Removing…",
            _ => now.Summary,
        };
        summary.Foreground = now.Attention.Length > 0 && !now.Running ? Ui.Caution : Ui.TextSecondary;
        progress.Visibility = now.Running || work is not null ? Visibility.Visible : Visibility.Collapsed;
        progress.IsIndeterminate = now.Progress is null;
        progress.Value = now.Progress ?? 0;
        power.IsOn = now.Enabled;
        if (now.Enabled || now.Missing.Count == 0) switchRefused.Text = "";
        switchRefused.Visibility = switchRefused.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        foreach (var (key, field) in fields)
        {
            var problem = given is { Ok: false } && given.Setting == key ? given.Message
                : now.LastRun is { } run && run.Setting == key && run.Error.Length > 0 ? run.Error : null;
            field.Update(now.Value(key), problem);
        }
        var names = shell.Model.Projects.Where(project => now.Projects.Contains(project.Id)).Select(project => project.Name).ToList();
        projects.Text = names.Count == 0 ? "None yet: turn it on in Project Settings" : string.Join(", ", names);
        answer.Severity = given is { Ok: true } ? InfoBarSeverity.Success : InfoBarSeverity.Error;
        answer.Message = given?.Message ?? "";
        AutomationProperties.SetName(answer, given is null ? "" : $"{(given.Ok ? "Done" : "Failed")}: {given.Message}");
        answer.IsOpen = given is not null;
        answer.Visibility = given is null ? Visibility.Collapsed : Visibility.Visible;
        isUpdating = false;

        Draw(schedule, ref drawnSchedule, $"{now.Every}|{now.NextRun}|{now.Fastest}|{isCustomPace}",
            () => now.Mode == "schedule" ? Schedule() : null);
        Draw(question, ref drawnQuestion, now.Running ? "" : $"{now.Question?.Title}|{now.Question?.Message}|{work}",
            () => now.Question is { } asked && !now.Running ? Question(asked, work) : null);
        Draw(buttons, ref drawnButtons, $"{now.Running}|{now.Missing.Count}|{work}|{Connectors.RunsHere}", () => Buttons(work));
    }

    /// Draws a part again only when what it shows changed, so a click or the focus isn't lost to a
    /// status line.
    private static void Draw(ContentControl part, ref string drawn, string key, Func<FrameworkElement?> build)
    {
        if (drawn == key) return;
        drawn = key;
        part.Content = build();
        part.Visibility = part.Content is null ? Visibility.Collapsed : Visibility.Visible;
    }

    private Grid Schedule()
    {
        const string custom = "custom";
        var paces = connector.Paces();
        var showsCustom = isCustomPace || !paces.Exists(pace => pace.Every == connector.Every);
        var refused = Ui.Text("", 12, null, Ui.Critical, wrap: true);
        refused.Visibility = Visibility.Collapsed;
        void Choose(string? every)
        {
            refused.Text = Connectors.SetEvery(id, every) ?? "";
            refused.Visibility = refused.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        }
        var menu = new ComboBox { Width = 340 }.Id($"connector-every-{id}", "How often");
        foreach (var (every, title) in paces.Append((Every: custom, Title: "Custom…")))
        {
            var item = new ComboBoxItem { Content = title, Tag = every };
            menu.Items.Add(item);
            if (every == (showsCustom ? custom : connector.Every)) menu.SelectedItem = item;
        }
        menu.SelectionChanged += (_, _) =>
        {
            if (menu.SelectedItem is not ComboBoxItem { Tag: string every }) return;
            isCustomPace = every == custom;
            if (isCustomPace) Update(connector);
            else Choose(every == connector.Fastest ? null : every);
        };
        var column = Ui.Column(6, menu);
        if (showsCustom)
        {
            var box = new TextBox { Text = connector.Every, Width = 340, FontFamily = Ui.Mono, PlaceholderText = "0 9 * * 1-5 or 2h" }
                .Id($"connector-custom-every-{id}", "Schedule");
            void Save()
            {
                if (box.Text.Trim() != connector.Every) Choose(box.Text);
            }
            box.LostFocus += (_, _) => Save();
            box.KeyDown += (_, e) =>
            {
                if (e.Key != VirtualKey.Enter) return;
                e.Handled = true;
                Save();
            };
            column.Children.Add(box);
            column.Children.Add(Ui.Text("A duration (30m, 2h) or a cron line in local time: minute, hour, day, month, weekday.",
                12, null, Ui.TextSecondary, wrap: true));
        }
        column.Children.Add(refused);
        if (connector.NextRun is { } next) column.Children.Add(Ui.Text($"Next run {Day.Timestamp(next)}", 12, null, Ui.TextSecondary));
        return Labeled("How often", column);
    }

    private Border Question(ConnectorQuestion asked, string? work)
    {
        var choices = new FlowPanel { Spacing = 8 };
        foreach (var choice in asked.Choices)
        {
            var button = Ui.Button(work == choice.Action ? $"{choice.Label}…" : choice.Label,
                () => _ = Choose(choice)).Id($"connector-choice-{id}-{choice.Action}");
            if (choice.Destructive) button.Foreground = Ui.Critical;
            button.IsEnabled = work is null;
            choices.Children.Add(button);
        }
        return new Border
        {
            Child = Ui.Column(8, Ui.Text(asked.Title, 14, FontWeights.SemiBold, wrap: true),
                asked.Message.Length == 0 ? null : Ui.Text(asked.Message, 13, null, Ui.TextSecondary, wrap: true), choices),
            Padding = new Thickness(14),
            CornerRadius = new CornerRadius(4),
            BorderBrush = Ui.Caution,
            BorderThickness = new Thickness(1),
        }.Id($"connector-question-{id}");
    }

    private Task Choose(ConnectorChoice choice) => Connectors.Choose(id, choice);

    private Grid Buttons(string? work)
    {
        var isBusy = work is not null || connector.Running;
        var left = new FlowPanel { Spacing = 8 };
        if (connector.Check)
        {
            var validate = Ui.Button("Validate", () => _ = Connectors.Check(id)).Id($"connector-validate-{id}");
            validate.IsEnabled = !isBusy;
            left.Children.Add(validate);
        }
        foreach (var action in connector.Actions)
        {
            var button = Ui.Button(action.Label, () => _ = Run(action)).Id($"connector-action-{id}-{action.Id}");
            button.IsEnabled = !isBusy;
            left.Children.Add(button);
        }
        // Reset and Remove tidy up outside first; stopping them halfway would leave that undone.
        var run = isBusy
            ? Ui.Button("Stop", () => Connectors.StopRun(id)).Id($"connector-stop-{id}")
            : Ui.Button("Run Now", () => Connectors.Run(id), accent: true).Id($"connector-run-{id}");
        run.IsEnabled = isBusy ? work is not ("reset" or "remove") : connector.Missing.Count == 0 && Connectors.RunsHere;
        var more = Ui.IconButton("\uE712", "More", () => { }).Id($"connector-more-{id}");
        more.Flyout = Ui.Menu(
            Ui.Item("Show Log", () => _ = ShowLog(), "\uE7C3", $"connector-log-{id}"),
            Ui.Item("Show Permissions", () => _ = ShowPermissions(), "\uE72E", $"connector-permissions-{id}"),
            Ui.Item("Show in File Explorer", () => Explorer.Open(connector.Folder), "\uE838"),
            connector.Website is { } site ? Ui.Item("Open Homepage", () => _ = Launcher.LaunchUriAsync(site), "\uE774") : null,
            Ui.Separator(),
            Ui.Item("Reset…", () => _ = Reset(), "\uE777", $"connector-reset-{id}", work is null),
            Ui.Item("Remove…", () => _ = Remove(), "\uE74D", $"connector-remove-{id}", work is null));
        return Ui.Columns("*,auto,auto", left, run.Margin(8, 0, 0, 0), more.Margin(4, 0, 0, 0));
    }

    private async Task Run(ConnectorAction action)
    {
        string? input = null;
        if (action.Input.Length > 0)
        {
            input = await ConnectorPicker.Pick(shell, owner, action.Input == "folder");
            if (input is null) return;
        }
        await Connectors.RunAction(id, action.Id, input);
    }

    private Task ShowLog()
    {
        var text = Connectors.Log(id);
        var log = new TextBlock
        {
            Text = text.Length == 0 ? "Nothing yet." : text,
            FontFamily = Ui.Mono,
            FontSize = 12,
            IsTextSelectionEnabled = true,
            TextWrapping = TextWrapping.Wrap,
        }.Id("connector-log-text");
        var scroll = new ScrollViewer { Content = log, MaxHeight = 420, MinWidth = 460 };
        // The newest lines are at the end.
        scroll.Loaded += (_, _) => scroll.DispatcherQueue.TryEnqueue(() => scroll.ChangeView(null, scroll.ScrollableHeight, null, true));
        return ask(new ContentDialog { Title = $"{connector.Name} Log", Content = scroll, CloseButtonText = "Done" }.Id("connector-log-dialog"));
    }

    private Task ShowPermissions() => ask(new ContentDialog
    {
        Title = $"What {connector.Name} can do",
        Content = Ui.Text(string.Join("\n", connector.Permissions.Select(permission => permission.Means)), 14, wrap: true),
        CloseButtonText = "OK",
    }.Id("connector-permissions-dialog"));

    /// For a connector that tidies up outside Mugen first, like S3 Sync leaving the bucket's list.
    private string TidyNote => connector.OnRemove && connector.Missing.Count == 0
        ? " It tidies up outside Mugen first, which can take a few seconds." : "";

    private async Task Reset()
    {
        var question = Dialogs.Confirmation($"Reset {connector.Name}?",
            "Its settings, saved secrets, and what it keeps on this PC (such as how far it has synced) are deleted, and it's "
            + "turned off, as when it was just added. Work items stay." + TidyNote, "Reset", destructive: true);
        if (await ask(question) == ContentDialogResult.Primary) await Connectors.Reset(id);
    }

    private async Task Remove()
    {
        var question = Dialogs.Confirmation($"Remove {connector.Name}?",
            "Its settings and saved secrets on this PC are deleted. Work items it made stay." + TidyNote, "Remove", destructive: true);
        if (await ask(question) == ContentDialogResult.Primary) await Connectors.Remove(id);
    }
}

/// Project Settings › Connectors: each connector that works per project, with a switch for this
/// project and its settings here. These save at once, like Settings, not with Save.
internal sealed partial class ProjectConnectors : UserControl
{
    public ProjectConnectors(MainWindow shell, string projectId)
    {
        IsTabStop = false;
        var column = Ui.Column(16);
        foreach (var connector in Shown(shell.Model)) column.Children.Add(Group(shell, projectId, connector));
        column.Children.Add(Ui.Caption("These save as you change them."));
        Content = column;
    }

    /// The connectors with settings of their own for each project.
    public static IEnumerable<ConnectorInfo> Shown(AppModel model) =>
        model.Connectors.All.Where(connector => connector.ProjectSettings.Count > 0);

    private static StackPanel Group(MainWindow shell, string projectId, ConnectorInfo connector)
    {
        var connectors = shell.Model.Connectors;
        var refused = Ui.Text("", 12, null, Ui.Critical, wrap: true).Id($"project-connector-note-{connector.Id}");
        refused.Visibility = Visibility.Collapsed;
        var summary = Ui.Text("", 12, null, Ui.TextSecondary, wrap: true);
        var power = new ToggleSwitch { OnContent = "", OffContent = "", MinWidth = 0 }
            .Id($"project-connector-switch-{connector.Id}", $"Turn {connector.Name} on or off for this project");
        var fields = new Dictionary<string, ConnectorFieldRow>(StringComparer.Ordinal);
        var saved = connectors.ForProject(connector.Id, projectId);
        var column = Ui.Column(12,
            Ui.Columns("*,auto", Ui.Column(2, Ui.Text(connector.Name, 14, FontWeights.SemiBold), summary), power), refused);
        // Shown while it's off too: one that needs a setting can't be turned on before it's filled in.
        foreach (var field in connector.ProjectSettings)
        {
            var row = new ConnectorFieldRow(shell, shell, connector.Id, field, projectId, saved.Values.Find(value => value.Key == field.Key));
            fields[field.Key] = row;
            column.Children.Add(row);
        }
        var isUpdating = false;
        void Update()
        {
            if (connectors.Find(connector.Id) is not { } now) return;
            var chosen = connectors.ForProject(now.Id, projectId);
            isUpdating = true;
            power.IsOn = chosen.Enabled;
            isUpdating = false;
            summary.Text = !chosen.Enabled ? "Off for this project"
                : now.Enabled ? now.Summary : $"{now.Name} itself is off: turn it on in Settings › Connectors.";
            foreach (var (key, field) in fields)
                field.Update(chosen.Values.Find(value => value.Key == key),
                    now.LastRun is { } run && run.Setting == key && run.Error.Length > 0 ? run.Error : null);
        }
        power.Toggled += (_, _) =>
        {
            if (isUpdating) return;
            var problem = connectors.SetEnabled(connector.Id, power.IsOn, projectId);
            refused.Text = problem ?? "";
            refused.Visibility = problem is null ? Visibility.Collapsed : Visibility.Visible;
            Update();
        };
        column.Loaded += (_, _) => connectors.Changed += Update;
        column.Unloaded += (_, _) => connectors.Changed -= Update;
        Update();
        return column;
    }
}
