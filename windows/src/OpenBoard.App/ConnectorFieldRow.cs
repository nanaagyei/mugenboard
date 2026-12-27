using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;
using Windows.System;

namespace OpenBoard.App;

/// One setting of a connector, drawn from its manifest field: the control its kind asks for, and its
/// help or an error under it. Every change saves at once; the core checks the value.
internal sealed partial class ConnectorFieldRow : UserControl
{
    private const double InputWidth = 340;

    private readonly MainWindow shell;
    private readonly Window owner;
    private readonly string connectorId;
    private readonly ConnectorField field;
    /// The project these settings are for, or null for the connector's own.
    private readonly string? projectId;
    private readonly Border control = new();
    private readonly TextBlock note = Ui.Text("", 12, null, Ui.TextSecondary, wrap: true);
    private ConnectorValue? value;
    private string? refused;
    private string? error;
    private bool isReplacing;
    private Func<string>? typed;
    private string saved = "";
    private List<ConnectorOption>? loaded;
    private CancellationTokenSource? loading;

    public ConnectorFieldRow(MainWindow shell, Window owner, string connectorId, ConnectorField field, string? projectId,
        ConnectorValue? value)
    {
        this.shell = shell;
        this.owner = owner;
        this.connectorId = connectorId;
        this.field = field;
        this.projectId = projectId;
        this.value = value;
        IsTabStop = false;
        var label = Ui.Text(field.Label, 14, wrap: true).Margin(0, 6, 16, 0);
        label.VerticalAlignment = VerticalAlignment.Top;
        control.MaxWidth = InputWidth;
        control.HorizontalAlignment = HorizontalAlignment.Left;
        control.Width = field.Kind == "toggle" ? double.NaN : InputWidth;
        note.MaxWidth = InputWidth;
        note.HorizontalAlignment = HorizontalAlignment.Left;
        Content = Ui.Columns("170,*", label, Ui.Column(4, control, note));
        Unloaded += (_, _) =>
        {
            Commit();
            loading?.Cancel();
        };
        Build();
    }

    private AppModel Model => shell.Model;
    private string IdBase => $"connector-field-{connectorId}-{field.Key}";

    /// Takes what is saved now, and an error a run or Validate pointed at this setting. What is being
    /// typed stays.
    public void Update(ConnectorValue? now, string? problem)
    {
        error = problem;
        ShowNote();
        if (now == value || IsBeingTyped) return;
        value = now;
        // What it shows already stays, and with it the focus.
        if (field.Kind is not ("secret" or "mapping") && field.Shown(now) == saved.ReplaceLineEndings("\n")) return;
        Build();
    }

    private bool IsBeingTyped => typed is not null && typed() != saved;

    /// Saves what was typed and not saved yet: the window closes, or the row goes away.
    public void Commit()
    {
        if (field.Kind != "secret" && IsBeingTyped) SaveText(typed!());
    }

    private void ShowNote()
    {
        var problem = refused ?? error;
        note.Text = problem ?? field.Help;
        note.Foreground = problem is null ? Ui.TextSecondary : Ui.Critical;
        note.Visibility = note.Text.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
        note.Id($"{IdBase}-note");
    }

    private void Save(string? json)
    {
        refused = Model.Connectors.Set(connectorId, field.Key, json, projectId);
        ShowNote();
    }

    private void SaveText(string text)
    {
        saved = text;
        Save(field.Typed(text));
    }

    private void Build()
    {
        typed = null;
        saved = field.Shown(value);
        control.Child = field.Kind switch
        {
            "secret" => Secret(),
            "toggle" => Toggle(),
            "choice" => Choice(),
            "project" => Menu(Model.Projects.Select(project => (project.Key, project.Name))),
            "lane" when projectId is not null => Menu(Model.LanesFor(projectId).Select(lane => (lane.Name, lane.Name))),
            "label" when projectId is not null => Menu(Model.LabelsFor(projectId).Select(label => (label.Name, label.Name))),
            "module" when projectId is not null => Menu(Model.ModulesFor(projectId).Select(module => (module.Name, module.Name))),
            "mapping" => Mapping(),
            "folder" or "file" => PathBox(),
            _ => Input(),
        };
        ShowNote();
    }

    /// Text that saves with Enter or when the field loses focus, not on every key.
    private TextBox Input()
    {
        var lines = field.Kind == "list";
        var box = new TextBox
        {
            Text = saved,
            AcceptsReturn = lines,
            TextWrapping = lines ? TextWrapping.Wrap : TextWrapping.NoWrap,
            MinHeight = lines ? 72 : 32,
            MaxHeight = lines ? 160 : double.PositiveInfinity,
            PlaceholderText = field.Placeholder.Length > 0 ? field.Placeholder
                : lines ? "One per line" : field.Required ? "Required" : "Optional",
        }.Id(IdBase, field.Label);
        // The box turns line breaks into its own.
        saved = box.Text;
        typed = () => box.Text;
        var isComposing = Ui.TrackComposition(box);
        box.LostFocus += (_, _) => Commit();
        box.KeyDown += (_, e) =>
        {
            if (lines || e.Key != VirtualKey.Enter) return;
            // Unhandled, Enter would press the default button of Project Settings.
            e.Handled = true;
            if (!isComposing()) Commit();
        };
        return box;
    }

    private Grid PathBox()
    {
        var box = Input();
        var browse = Ui.Button("Browse…", async () =>
        {
            if (await ConnectorPicker.Pick(shell, owner, field.Kind == "folder") is not { } path) return;
            box.Text = path;
            Commit();
        }).Id($"{IdBase}-browse", $"Browse for {field.Label}");
        return Ui.Columns("*,auto", box, browse.Margin(8, 0, 0, 0));
    }

    private ToggleSwitch Toggle()
    {
        var toggle = new ToggleSwitch { IsOn = saved == "true", OnContent = "On", OffContent = "Off", MinWidth = 0 }
            .Id(IdBase, field.Label);
        toggle.Toggled += (_, _) => SaveText(toggle.IsOn ? "true" : "false");
        return toggle;
    }

    /// A secret is never shown again once saved: only that it's there, with Replace and Remove.
    private FrameworkElement Secret()
    {
        var isSaved = value?.SecretSaved ?? false;
        if (isSaved && !isReplacing)
        {
            return Ui.Row(8, Ui.Icon("\uE72E", 14, Ui.TextSecondary), Ui.Caption("Saved").Margin(0, 0, 8, 0),
                Ui.Button("Replace…", () =>
                {
                    isReplacing = true;
                    Build();
                }).Id($"{IdBase}-replace"),
                Ui.Button("Remove", () => Save(null)).Id($"{IdBase}-remove"));
        }
        var box = new PasswordBox { PlaceholderText = isSaved ? "New value" : field.Required ? "Required" : "Optional" }
            .Id(IdBase, field.Label);
        typed = () => box.Password;
        saved = "";
        void SaveSecret()
        {
            if (box.Password.Length == 0) return;
            var json = field.Typed(box.Password);
            // Emptied first, so it isn't taken for something still being typed.
            box.Password = "";
            isReplacing = false;
            Save(json);
            Build();
        }
        var save = Ui.Button("Save", SaveSecret).Id($"{IdBase}-save", $"Save {field.Label}");
        save.IsEnabled = false;
        box.PasswordChanged += (_, _) => save.IsEnabled = box.Password.Length > 0;
        box.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            SaveSecret();
        };
        var cancel = !isSaved ? null : Ui.Button("Cancel", () =>
        {
            isReplacing = false;
            Build();
        }).Id($"{IdBase}-cancel");
        return Ui.Columns("*,auto,auto", box, save.Margin(8, 0, 0, 0), cancel?.Margin(8, 0, 0, 0));
    }

    /// The field's own options, or the ones the connector looks up, loaded when asked since that runs
    /// its program.
    private FrameworkElement Choice()
    {
        if (field.OptionsFrom.Length == 0) return Menu(field.Options.Select(option => (option, option)));
        var menu = Menu((loaded ?? new()).Select(option => (option.Value, option.Label)));
        var isLoading = loading is not null;
        var load = isLoading
            ? Ui.IconButton("\uE711", "Stop loading the choices", () => loading?.Cancel())
            : Ui.IconButton("\uE72C", loaded is null ? "Load the choices" : "Load the choices again", () => _ = Load());
        load.Id($"{IdBase}-load");
        return Ui.Columns("*,auto,auto", menu,
            isLoading ? new ProgressRing { Width = 16, Height = 16, IsActive = true }.Margin(8, 0, 0, 0) : null,
            load.Margin(4, 0, 0, 0));
    }

    private async Task Load()
    {
        if (loading is not null) return;
        using var cancel = loading = new CancellationTokenSource();
        refused = null;
        Build();
        try { loaded = await Model.Connectors.Options(connectorId, field.OptionsFrom, cancel.Token); }
        catch (CoreException failure)
        {
            if (!cancel.IsCancellationRequested) refused = failure.UserMessage;
        }
        loading = null;
        Build();
    }

    private ComboBox Menu(IEnumerable<(string Value, string Label)> choices)
    {
        var current = saved;
        var items = choices.ToList();
        if (current.Length > 0 && !items.Exists(item => item.Value == current)) items.Insert(0, (current, current));
        if (!field.Required || current.Length == 0) items.Insert(0, ("", "None"));
        var box = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch }.Id(IdBase, field.Label);
        foreach (var (choice, label) in items)
        {
            var item = new ComboBoxItem { Content = label, Tag = choice };
            box.Items.Add(item);
            if (choice == current) box.SelectedItem = item;
        }
        box.SelectionChanged += (_, _) =>
        {
            if (box.SelectedItem is ComboBoxItem { Tag: string choice }) SaveText(choice);
        };
        return box;
    }

    /// Pairs, such as a label there and a lane here.
    private StackPanel Mapping()
    {
        var pairs = field.Mapping(value);
        void SavePairs()
        {
            Save(pairs.Count == 0 ? null : Json.Write(pairs));
            if (refused is not null) Build();
        }
        var column = Ui.Column(6);
        foreach (var (from, to) in pairs)
        {
            var remove = Ui.IconButton("\uE711", $"Remove {from}", () =>
            {
                pairs.Remove(from);
                SavePairs();
            }, 12).Id($"{IdBase}-remove-{from}");
            column.Children.Add(Ui.Columns("*,auto,*,auto", Ui.Text(from), Arrow(), Ui.Text(to), remove));
        }
        var left = new TextBox { PlaceholderText = "From" }.Id($"{IdBase}-from", $"{field.Label}, from");
        var right = new TextBox { PlaceholderText = "To" }.Id($"{IdBase}-to", $"{field.Label}, to");
        var add = Ui.Button("Add", () =>
        {
            pairs[left.Text.Trim()] = right.Text.Trim();
            // Emptied first, so the pairs saved now are drawn.
            left.Text = right.Text = "";
            SavePairs();
        }).Id($"{IdBase}-add", $"Add to {field.Label}");
        void Ready() => add.IsEnabled = !string.IsNullOrWhiteSpace(left.Text) && !string.IsNullOrWhiteSpace(right.Text);
        left.TextChanged += (_, _) => Ready();
        right.TextChanged += (_, _) => Ready();
        Ready();
        column.Children.Add(Ui.Columns("*,auto,*,auto", left, Arrow(), right, add.Margin(8, 0, 0, 0)));
        return column;

        static FontIcon Arrow() => Ui.Icon("\uE72A", 12, Ui.TextTertiary).Margin(8, 0, 8, 0);
    }
}

/// Asks for a file or a folder; a test run answers with `APP_PICK_FOLDER`, one path per pick (`;`).
internal static class ConnectorPicker
{
    private static readonly Queue<string> Answers =
        new((Environment.GetEnvironmentVariable("APP_PICK_FOLDER") ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries));

    public static async Task<string?> Pick(MainWindow shell, Window owner, bool folder)
    {
        if (shell.Launch.IsTest && Answers.TryDequeue(out var answer)) return answer;
        try
        {
            var window = WinRT.Interop.WindowNative.GetWindowHandle(owner);
            if (folder)
            {
                var folders = new Windows.Storage.Pickers.FolderPicker();
                folders.FileTypeFilter.Add("*");
                WinRT.Interop.InitializeWithWindow.Initialize(folders, window);
                return (await folders.PickSingleFolderAsync())?.Path;
            }
            var files = new Windows.Storage.Pickers.FileOpenPicker();
            files.FileTypeFilter.Add("*");
            WinRT.Interop.InitializeWithWindow.Initialize(files, window);
            return (await files.PickSingleFileAsync())?.Path;
        }
        catch (System.Runtime.InteropServices.COMException error)
        {
            shell.ShowError(error.Message);
            return null;
        }
    }
}
