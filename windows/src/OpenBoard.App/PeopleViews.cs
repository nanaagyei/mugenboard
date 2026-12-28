using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using OpenBoard.Core;
using Windows.System;

namespace OpenBoard.App;

/// Small parts that show people: their round picture, a row of faces, and who an item can go to.
internal static class PersonParts
{
    public const string Glyph = "\uE716";
    /// How many faces there is room for in the header and the sidebar.
    private const int MostFaces = 3;

    /// Someone's emoji, or their initials, on their color.
    public static Border Picture(string name, string color, string icon, double size)
    {
        var tint = Ui.Token(color.Length == 0 ? "blue" : color);
        var letters = icon.Length > 0 ? icon : Member.InitialsOf(name);
        var text = new TextBlock
        {
            Text = letters,
            FontSize = size * (icon.Length > 0 ? 0.55 : letters.Length > 1 ? 0.4 : 0.5),
            FontWeight = icon.Length > 0 ? FontWeights.Normal : FontWeights.SemiBold,
            Foreground = icon.Length > 0 ? Ui.TextPrimary : Ui.Solid(Microsoft.UI.Colors.White),
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        };
        if (icon.Length > 0) text.FontFamily = new FontFamily("Segoe UI Emoji");
        return new Border
        {
            Width = size, Height = size, CornerRadius = new CornerRadius(size / 2),
            // Dark enough for white letters; behind an emoji only a tint.
            Background = icon.Length > 0 ? Ui.Solid(Ui.Token(color.Length == 0 ? "blue" : color, 0.3)) : Ui.Solid(Ui.Darken(tint, 0.35)),
            Child = text,
            VerticalAlignment = VerticalAlignment.Center,
        };
    }

    public static Border Picture(Member member, double size) => Picture(member.Name, member.Color, member.Icon, size);

    /// Who a card or a row is assigned to.
    public static Border Assignee(Member member, double size) =>
        Picture(member, size).Tip(member.IsMe ? "Assigned to you" : $"Assigned to {member.Name}");

    /// Everyone who is in a shared project, the others first: people know they are in themselves.
    public static StackPanel Faces(AppModel model, SharedProject shared, double size, Brush? ink = null)
    {
        var row = Ui.Row(2);
        row.VerticalAlignment = VerticalAlignment.Center;
        var here = model.People.Where(member => shared.People.Contains(member.Id)).OrderBy(member => member.IsMe).ToList();
        foreach (var member in here.Take(MostFaces)) row.Children.Add(Picture(member, size).Tip(member.IsMe ? $"{member.Name} (you)" : member.Name));
        if (here.Count > MostFaces) row.Children.Add(Ui.Text($"+{here.Count - MostFaces}", 11, null, ink ?? Ui.TextSecondary));
        return row;
    }

    /// The person here first, then everyone else in the project.
    public static IEnumerable<MenuFlyoutItemBase> AssignItems(AppModel model, TaskItem task)
    {
        var group = $"assignee-{task.Id}";
        MenuFlyoutItemBase Choice(string title, string id, bool isOn, Action pick)
        {
            var item = Ui.Radio(title, group, isOn, pick);
            AutomationProperties.SetAutomationId(item, id);
            return item;
        }
        yield return Choice("Me", "assign-me", model.IsMine(task), () => model.AssignToMe(task));
        foreach (var member in model.PeopleIn(task.ProjectId).Where(member => !member.IsMe))
            yield return Choice(member.Name, $"assign-{member.Name}", member.Id == task.AssigneeId, () => model.Assign(task, member.Id));
        yield return Choice("No One", "assign-no-one", task.AssigneeId is null, () => model.Assign(task, null));
        yield return Ui.Separator();
        yield return Ui.Item("People in This Project…", () =>
        {
            if (model.ProjectOf(task) is { } project) model.SharingSheet = new SharingSheet.People(project);
        }, Glyph, "assign-people");
    }

    /// Asks for the name of the person here the first time it's needed, then assigns the item to them.
    public static ContentDialog AskName(AppModel model, TaskItem task)
    {
        var name = new TextBox { PlaceholderText = "Your name" }.Id("ask-name", "Your name");
        var problem = Ui.Text("", 13, null, Ui.Caution, wrap: true).Id("ask-name-problem");
        var dialog = new ContentDialog
        {
            Title = "What’s Your Name?",
            Content = Ui.Column(10, Ui.Text("It shows on what you do and on work items assigned to you. Change it in Settings.", wrap: true), name, problem).Width(400),
            PrimaryButtonText = "Assign to Me", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary,
        }.Id("ask-name-dialog");
        dialog.PrimaryButtonClick += (_, e) =>
        {
            if (model.ProblemSavingName(name.Text) is not { } wrong)
            {
                model.AssignToMe(task);
                return;
            }
            problem.Text = wrong;
            e.Cancel = true;
        };
        return dialog;
    }
}

/// Settings › General: the person at this computer. The name saves on Enter or on leaving the field;
/// the picture and its color at once, when there is a name.
internal sealed partial class ProfileView : UserControl
{
    private readonly MainWindow shell;
    private readonly AppModel model;
    private readonly TextBox name = new() { PlaceholderText = "Not set", Width = 200 };
    private readonly Button picture = new() { Padding = new Thickness(2), MinWidth = 0, CornerRadius = new CornerRadius(16) };
    private readonly TextBlock problem = Ui.Text("", 12, null, Ui.Caution, wrap: true).Id("setting-name-problem");

    public ProfileView(MainWindow shell)
    {
        this.shell = shell;
        model = shell.Model;
        IsTabStop = false;
        name.Id("setting-your-name", "Your name");
        picture.Tip("Choose an emoji and a color").Id("setting-your-picture", "Your picture");
        problem.MaxWidth = 240;
        var isComposing = Ui.TrackComposition(name);
        name.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Enter || isComposing()) return;
            e.Handled = true;
            SaveName();
        };
        name.LostFocus += (_, _) => SaveName();
        picture.Click += (_, _) => Choose();
        Content = Ui.Column(4, Ui.Row(8, picture, name), problem);
        Show();
        Loaded += (_, _) => model.Reloaded += Show;
        Unloaded += (_, _) => model.Reloaded -= Show;
    }

    private void Show()
    {
        var saved = model.Profile;
        picture.Content = PersonParts.Picture(saved.Name, saved.Color, saved.Icon, 26);
        picture.IsEnabled = saved.Name.Length > 0;
        if (name.FocusState == FocusState.Unfocused) name.Text = saved.Name;
    }

    private void SaveName()
    {
        var typed = name.Text.Trim();
        // Without a name there is no one to save yet, and an emptied field means the old name.
        if (typed.Length == 0) name.Text = model.Profile.Name;
        else Save(model.Profile with { Name = typed });
    }

    private void Save(Profile wanted)
    {
        problem.Text = model.ProblemSaving(wanted) ?? "";
        Show();
    }

    private void Choose()
    {
        var saved = model.Profile;
        var colors = new ContentControl { IsTabStop = false };
        void ShowColors() => colors.Content = ProjectSettingsDialog.Swatches(model.Profile.Color, color =>
        {
            Save(model.Profile with { Color = color });
            ShowColors();
        });
        ShowColors();
        Ui.Flyout(picture, Ui.Column(10,
            IconPicker.Build(shell, new Project { Icon = saved.Icon, Color = saved.Color }, icon => Save(model.Profile with { Icon = icon }), compact: true, onlyEmoji: true),
            colors));
    }
}

/// Project Settings › People: their pictures, how sharing is doing, and the way to the rest. `leave`
/// saves and closes the settings first, and says whether that went well.
internal sealed partial class ProjectPeopleView : UserControl
{
    public ProjectPeopleView(AppModel model, Project project, Func<bool> leave)
    {
        IsTabStop = false;
        var here = model.PeopleIn(project.Id);
        var faces = Ui.Row(4);
        foreach (var member in here.Take(6)) faces.Children.Add(PersonParts.Picture(member, 24).Tip(member.Name));
        if (here.Count > 6) faces.Children.Add(Ui.Caption($"+{here.Count - 6}"));
        if (here.Count == 0) faces.Children.Add(Ui.Caption("Only you"));
        var shared = model.Sharing.Of(project.Id);
        void Open(SharingSheet sheet)
        {
            if (leave()) model.SharingSheet = sheet;
        }
        var share = shared is not null ? null : Ui.Button("Share Project…", () => Open(new SharingSheet.Share(project))).Id("project-share");
        var manage = Ui.Button("People…", () => Open(new SharingSheet.People(project))).Id("project-people");
        Content = Ui.Column(8,
            Ui.Columns("*,auto", faces, Ui.Row(8, share, manage)),
            Ui.Text(shared?.Line ?? "Only on this computer.", 13, null, Ui.TextSecondary, wrap: true).Id("project-sharing-line"));
    }
}
