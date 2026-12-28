using System.Globalization;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

/// What others changed in a shared project: the line above its page, the dot on cards and rows, and
/// the Activity page.
internal static class NewsParts
{
    /// The list of what is new ends with how many more there are.
    private const int MostNew = 12;

    /// What changed on an item since the person here last looked, a line for each who did.
    public static string Told(AppModel model, string taskId) => string.Join('\n', model.NewsOn(taskId).Select(entry => entry.Line));

    public static FrameworkElement? Dot(AppModel model, TaskItem task)
    {
        var told = Told(model, task.Id);
        // A shape alone takes no pointer around it, so its tip would hardly show.
        return told.Length == 0 ? null : new Border
        {
            Child = Ui.Dot(Ui.AccentColor, 7), Padding = new Thickness(3), Background = Ui.Transparent,
        }.Tip(told);
    }

    public static FrameworkElement? Banner(AppModel model)
    {
        if (model.News.Summary.Length == 0) return null;
        var show = Ui.Button("See What Changed", () => { if (model.SelectedProject is { } project) model.ShowActivity(project); }).Id("news-show");
        var line = Ui.Columns("auto,*,auto,auto",
            Ui.Dot(Ui.AccentColor, 8).Margin(0, 0, 10, 0),
            Ui.Text(model.News.Summary, 14).Tip(model.News.Summary).Id("news-summary", model.News.Summary),
            show.Margin(12, 0, 0, 0),
            Ui.IconButton("\uE711", "Mark as read (Ctrl+Alt+W)", model.MarkNewsRead, 12).Id("news-read").Margin(4, 0, 0, 0));
        return new Border
        {
            Child = line, Padding = new Thickness(24, 6, 16, 6), Background = Ui.SubtleSecondary,
            BorderBrush = Ui.Divider, BorderThickness = new Thickness(0, 0, 0, 1),
        };
    }

    /// Whose changes the page shows.
    public static FrameworkElement PersonMenu(AppModel model, Project project)
    {
        var people = model.People.Where(member => member.ProjectId == project.Id).ToList();
        var chosen = people.FirstOrDefault(member => member.Id == model.ActivityPerson)?.Name ?? "Everyone";
        MenuFlyoutItemBase Choice(string title, string? id) =>
            Ui.Radio(title, "activity-person", model.ActivityPerson == id, () => model.ActivityPerson = id);
        var items = new List<MenuFlyoutItemBase> { Choice("Everyone", null) };
        items.AddRange(people.Select(member => Choice(member.State == MemberState.Removed ? $"{member.Name} (left)" : member.Name, member.Id)));
        return new DropDownButton
        {
            Content = Ui.Row(8, Ui.Icon(PersonParts.Glyph, 14), Ui.Text(chosen)),
            Flyout = Ui.Menu(items.ToArray()),
        }.Tip("Whose changes to show").Id("activity-person", $"Changes by {chosen}");
    }

    /// What is new first, then everything by day.
    public static FrameworkElement Page(AppModel model)
    {
        var column = Ui.Column(20);
        column.Padding = new Thickness(24, 20, 24, 32);
        var news = model.News;
        if (news.Entries.Count > 0 && model.ActivityPerson is null)
        {
            var list = Ui.Column(0,
                Ui.Columns("auto,*,auto", Ui.Dot(Ui.AccentColor, 8).Margin(0, 0, 8, 0), Ui.BodyStrong("Since you last looked").Id("activity-new"),
                    Ui.Button("Mark as Read", model.MarkNewsRead).Tip("Mark as read (Ctrl+Alt+W)").Id("activity-read")),
                Ui.Text(news.Summary, 14, wrap: true).Margin(0, 0, 0, 6));
            foreach (var entry in news.Entries.Take(MostNew)) list.Children.Add(Row(model, entry, entry.Time.ToString("g", CultureInfo.CurrentCulture)));
            if (news.Entries.Count > MostNew) list.Children.Add(Ui.Caption($"and {news.Entries.Count - MostNew} more below"));
            column.Children.Add(Ui.Card(list));
        }
        if (model.Activity.Entries.Count == 0) column.Children.Add(Ui.Text("Nothing here yet", 14, null, Ui.TextSecondary));
        foreach (var (title, entries) in model.Activity.Days(DateTime.Now))
        {
            var day = Ui.Column(0, Ui.BodyStrong(title).Id("activity-day").Margin(0, 0, 0, 4));
            foreach (var entry in entries)
            {
                day.Children.Add(new Border { Height = 1, Background = Ui.Divider });
                day.Children.Add(Row(model, entry, entry.Time.ToString("t", CultureInfo.CurrentCulture)));
            }
            column.Children.Add(day);
        }
        if (model.Activity.Before is not null)
            column.Children.Add(Ui.Button("Show Earlier", model.ShowEarlierActivity).Id("activity-earlier").Align(HorizontalAlignment.Center));
        return column;
    }

    private static FrameworkElement Row(AppModel model, NewsEntry entry, string when)
    {
        var member = model.People.FirstOrDefault(person => person.Id == entry.MemberId);
        var words = Ui.Column(1,
            Ui.Columns("auto,*",
                entry.Name.Length == 0 ? null : Ui.Text(entry.Name, 12, FontWeights.Medium, Ui.TextSecondary).Margin(0, 0, 8, 0),
                Ui.BodyStrong(entry.DisplayTitle)),
            Ui.Caption(entry.Line).Tip(entry.Line));
        var row = Ui.Columns("auto,*,auto",
            (member is null ? (FrameworkElement)Ui.Icon(PersonParts.Glyph, 16, Ui.TextSecondary).Width(24) : PersonParts.Picture(member, 24)).Margin(0, 0, 12, 0),
            words, Ui.Caption(when, Ui.TextTertiary).Margin(12, 0, 0, 0));
        if (!entry.IsHere) return row.Margin(0, 6, 0, 6);
        var open = Ui.Subtle(row, () => model.Open(entry));
        AutomationProperties.SetName(open, $"{entry.Name} {entry.DisplayTitle}, {entry.Line}, {when}");
        return open;
    }
}
