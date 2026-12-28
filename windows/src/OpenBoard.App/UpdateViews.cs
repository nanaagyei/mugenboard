using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

/// A newer Mugen, said quietly: a question once, whether it may look, then a card in the sidebar when one
/// is out, and both in Settings.
internal static class UpdateParts
{
    public const string Glyph = "\uE896";

    /// Above the projects in the sidebar, or nothing.
    public static FrameworkElement? Card(MainWindow shell)
    {
        var model = shell.Model;
        if (model.AsksAboutUpdates)
        {
            return Card(Ui.Column(8,
                Ui.Text("Tell you about updates?", 14, FontWeights.SemiBold, shell.Sidebar.PrimaryInk, wrap: true),
                Ui.Text(AppModel.UpdateQuestion, 12, null, shell.Sidebar.SecondaryInk, wrap: true),
                Ui.Row(8,
                    Ui.Button("Yes", () => _ = model.AllowUpdateChecks(true), accent: true).Id("updates-yes"),
                    Ui.Button("No", () => _ = model.AllowUpdateChecks(false)).Id("updates-no"))));
        }
        if (model.NewVersion is not { } found) return null;
        var hide = Ui.IconButton("\uE711", "Hide until the next version", model.HideNewVersion, 12).Id("updates-hide");
        var title = Ui.Text($"Mugen {found.Version} is available", 14, FontWeights.SemiBold, shell.Sidebar.PrimaryInk, wrap: true).Id("updates-title");
        title.VerticalAlignment = VerticalAlignment.Center;
        return Card(Ui.Column(8,
            Ui.Columns("*,auto", title, hide),
            Ui.Button("What’s new…", () => model.VersionBeingRead = found).Id("updates-whats-new")));
    }

    private static Border Card(UIElement content) => new()
    {
        Child = content,
        Padding = new Thickness(12, 10, 12, 12),
        Margin = new Thickness(8, 4, 8, 4),
        CornerRadius = new CornerRadius(8),
        Background = Ui.IsDark ? Ui.Solid(Ui.Argb(0x18, 0xFF, 0xFF, 0xFF)) : Ui.Solid(Ui.Argb(0x10, 0, 0, 0)),
    };

    /// What a version brings, and the way to its download.
    public static ContentDialog WhatsNew(MainWindow shell, NewVersion version)
    {
        var notes = new ScrollViewer
        {
            Content = MarkdownEditor.Shown(shell, version.Notes.Length > 0 ? version.Notes : "This version has no notes.", ""),
            MaxHeight = 360,
        };
        var how = Ui.Text("Download it, close Mugen, and replace its folder with the new one.", 13, null, Ui.TextSecondary, wrap: true);
        var dialog = new ContentDialog
        {
            Title = $"Mugen {version.Version}",
            Content = Ui.Column(12, notes, how).Width(440),
            PrimaryButtonText = "Download",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        }.Id("release-notes");
        dialog.PrimaryButtonClick += (_, _) => GitHubParts.OpenPage(version.Page);
        return dialog;
    }

    /// The control in Settings: the switch, what is known, and Check now. The window doesn't follow the
    /// model, so it shows each answer itself.
    public static FrameworkElement Settings(AppModel model)
    {
        var line = Ui.Text("", 13, null, Ui.TextSecondary, wrap: true).Id("updates-line");
        line.MaxWidth = 200;
        line.HorizontalAlignment = HorizontalAlignment.Right;
        line.TextAlignment = TextAlignment.Right;
        if (model.Update.Current.Length == 0)
        {
            line.Text = "This Mugen was built from source, so it can’t tell which version is newer.";
            return line;
        }
        var daily = new ToggleSwitch { IsOn = model.Update.Permission == UpdatePermission.Yes, OnContent = "On", OffContent = "Off", MinWidth = 0 }.Id("setting-updates");
        var button = new Button().Id("updates-check");
        void Show(string? problem = null)
        {
            line.Text = problem ?? model.Update.Line;
            button.Content = model.Update.NewVersion is null ? "Check now" : "Download…";
            button.IsEnabled = true;
        }
        daily.Toggled += async (_, _) =>
        {
            await model.AllowUpdateChecks(daily.IsOn);
            Show();
        };
        button.Click += async (_, _) =>
        {
            if (model.Update.NewVersion is { } found)
            {
                GitHubParts.OpenPage(found.Page);
                return;
            }
            button.IsEnabled = false;
            line.Text = "Checking…";
            Show(await model.CheckForUpdate());
        };
        Show();
        var controls = Ui.Row(12, button, daily);
        controls.HorizontalAlignment = HorizontalAlignment.Right;
        // The line above, so the row's own words keep their room.
        return Ui.Column(8, line, controls);
    }
}
