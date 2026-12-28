using System.Globalization;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

/// What others did that is for the person here: mentions, comments, answers, and items assigned to them.
public sealed class InboxView
{
    public const string Glyph = "\uE715";
    private readonly MainWindow shell;
    private readonly ScrollViewer scroll = new() { HorizontalScrollMode = ScrollMode.Disabled };
    private readonly ContentControl host = new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch, IsTabStop = false,
    };
    private string? drawn;

    public FrameworkElement Element => host;
    private AppModel Model => shell.Model;

    public InboxView(MainWindow shell)
    {
        this.shell = shell;
        host.Id("inbox-page");
    }

    public void Render()
    {
        var inbox = Model.Inbox;
        // A redraw takes the focus away, so only when something shows differently.
        var now = $"{Ui.IsDark}|{Ui.AccentColor}|{inbox.Unread}|{string.Join('|', inbox.Entries)}|{string.Join('|', Model.People)}";
        if (now == drawn) return;
        drawn = now;
        if (inbox.Entries.Count == 0)
        {
            host.Content = Ui.Unavailable(Glyph, "Nothing Here Yet",
                "When someone writes @ and your name, comments on an item of yours, or assigns one to you, it shows here.").Id("inbox-empty");
            return;
        }
        var all = Ui.Button("Mark All as Read", Model.MarkInboxRead).Id("inbox-read");
        all.Visibility = inbox.Unread > 0 ? Visibility.Visible : Visibility.Collapsed;
        var head = Ui.Columns("*,auto", Ui.Column(4, Ui.Title("Inbox").Id("inbox-title"),
            Ui.Text("Mentions, answers, and items assigned to you. Nobody sees what you read.", 14, null, Ui.TextSecondary, wrap: true)),
            all.Margin(12, 0, 0, 0).Align(vertical: VerticalAlignment.Center));
        var list = Ui.Column(0);
        foreach (var entry in inbox.Entries)
        {
            if (list.Children.Count > 0) list.Children.Add(new Border { Height = 1, Background = Ui.Divider });
            list.Children.Add(Row(entry));
        }
        var column = Ui.Column(20, head, Ui.Card(list));
        column.Padding = new Thickness(32, 28, 32, 32);
        column.MaxWidth = 1100;
        column.HorizontalAlignment = HorizontalAlignment.Left;
        // Left-aligned, the column would be only as wide as its longest line.
        column.SetBinding(FrameworkElement.WidthProperty, new Microsoft.UI.Xaml.Data.Binding { Source = scroll, Path = new PropertyPath("ViewportWidth") });
        scroll.Content = column;
        host.Content = scroll;
    }

    private Button Row(InboxEntry entry)
    {
        var member = Model.People.FirstOrDefault(person => person.Id == entry.MemberId);
        var said = entry.Short.Length == 0 ? null : Ui.Text(entry.Short, 14, wrap: true);
        if (said is not null) said.MaxLines = 3;
        var place = Model.ProjectWithId(entry.ProjectId) is { } project ? $"{entry.About} · {project.Name}" : entry.About;
        var when = entry.Time.ToString("g", CultureInfo.CurrentCulture);
        // Always there, so the names stand below each other.
        var dot = Ui.Dot(Ui.AccentColor, 8);
        dot.Opacity = entry.Unread ? 1 : 0;
        var row = Ui.Columns("auto,auto,*,auto", dot.Margin(0, 0, 10, 0),
            (member is null ? (FrameworkElement)Ui.Icon(PersonParts.Glyph, 16, Ui.TextSecondary).Width(28) : PersonParts.Picture(member, 28)).Margin(0, 0, 12, 0),
            Ui.Column(2, Ui.Text(entry.Line, 14, entry.Unread ? FontWeights.SemiBold : FontWeights.Normal), said, Ui.Caption(place)),
            Ui.Caption(when, Ui.TextTertiary).Margin(12, 0, 0, 0));
        var open = Ui.Subtle(row, () => Model.Open(entry)).Id($"inbox-{entry.Name}");
        AutomationProperties.SetName(open, $"{(entry.Unread ? "Unread. " : "")}{entry.Line}, {entry.About}. {entry.Short} {when}");
        return open;
    }
}
