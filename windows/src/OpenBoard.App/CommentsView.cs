using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using OpenBoard.Core;
using Windows.System;

namespace OpenBoard.App;

/// The comments below a work item, and the field to write one, where "@" lists the people of the project.
/// The field stays while the comments are drawn again, so typing isn't disturbed.
internal sealed class CommentsView
{
    private sealed record Draft(string Text, string? Editing);

    private readonly MainWindow shell;
    private readonly StackPanel list = new() { Spacing = 12 };
    private readonly StackPanel choices = new() { Spacing = 0, Visibility = Visibility.Collapsed };
    private readonly TextBox box = new()
    {
        AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MinHeight = 56, MaxHeight = 200,
        PlaceholderText = "Write a comment, @ to mention someone",
    };
    private readonly Button send;
    private readonly Button cancel;
    private readonly ContentControl heading = new() { IsTabStop = false };
    /// What isn't sent yet, by work item, so it is still there after looking elsewhere.
    private readonly Dictionary<string, Draft> drafts = new();
    private TaskItem? task;
    private string? editing;
    private string? drawn;
    private MentionChoices found = new();
    private int chosen;

    public StackPanel Element { get; }
    private AppModel Model => shell.Model;

    public CommentsView(MainWindow shell)
    {
        this.shell = shell;
        send = Ui.Button("Comment", Send, accent: true).Tip("Ctrl+Enter").Id("comment-send");
        cancel = Ui.Button("Cancel", () => Put("", null)).Id("comment-cancel");
        box.Id("comment-text", "Write a comment");
        var isComposing = Ui.TrackComposition(box, Typed);
        box.TextChanged += (_, _) =>
        {
            if (!isComposing()) Typed();
        };
        // Before the field takes Enter and the arrows for itself.
        box.PreviewKeyDown += (_, e) => e.Handled = !isComposing() && Takes(e.Key);
        box.LostFocus += (_, _) =>
        {
            // A click on one of them takes the focus first.
            if (FocusManager.GetFocusedElement(box.XamlRoot) is not Button { Tag: Member }) Suggest(new());
        };
        var actions = Ui.Row(8, cancel, send);
        actions.HorizontalAlignment = HorizontalAlignment.Right;
        Element = Ui.Column(8, heading, list, choices, box, actions);
        ShowButtons();
    }

    private string Written => box.Text.Replace("\r\n", "\n").Replace('\r', '\n');

    public void Render(TaskItem shown)
    {
        if (shown.Id != task?.Id)
        {
            task = shown;
            var draft = drafts.GetValueOrDefault(shown.Id) ?? new("", null);
            Put(draft.Text, draft.Editing);
        }
        task = shown;
        var comments = Model.Comments(shown.Id);
        // By value: a record compares its list of mentions by reference.
        var now = $"{shown.Id}|{Ui.IsDark}|{Ui.AccentColor}|{string.Join('|', Model.People)}|"
            + string.Join('|', comments.Select(one => $"{one.Id}{one.Who}{one.Text}{one.EditedAt}"));
        if (now == drawn) return;
        drawn = now;
        heading.Content = Ui.Row(6, Ui.BodyStrong("Comments"), comments.Count == 0 ? null : Ui.Caption($"{comments.Count}").Id("comments-count"));
        list.Children.Clear();
        foreach (var comment in comments) list.Children.Add(Line(comment));
        list.Visibility = comments.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private Grid Line(Comment comment)
    {
        var member = Model.People.FirstOrDefault(person => person.Id == comment.MemberId);
        var when = comment.Time.ToString("g", CultureInfo.CurrentCulture) + (comment.EditedAt is null ? "" : " · edited");
        Button? more = null;
        if (comment.IsMine)
        {
            more = Ui.IconButton("\uE712", "Edit or delete this comment", () => { }, 12).Id("comment-more");
            more.Click += (_, _) => Ui.Menu(
                Ui.Item("Edit", () => { Put(comment.Text, comment.Id); box.Focus(FocusState.Programmatic); }, "\uE70F", "comment-edit"),
                Ui.Item("Delete…", () => _ = Delete(comment), "\uE74D", "comment-delete")).ShowAt(more);
        }
        var words = MarkdownEditor.Shown(shell, comment.Text, comment.TaskId);
        MarkMentions(words, comment.Mentions);
        return Ui.Columns("auto,*",
            (member is null ? (FrameworkElement)Ui.Icon(PersonParts.Glyph, 16, Ui.TextSecondary).Width(24) : PersonParts.Picture(member, 24))
                .Margin(0, 2, 10, 0).Align(vertical: VerticalAlignment.Top),
            Ui.Column(2, Ui.Columns("auto,*,auto", Ui.BodyStrong(comment.Who).Id("comment-who"), Ui.Caption(when).Margin(8, 0, 0, 0), more), words));
    }

    /// The names of mentioned people stand out in the accent.
    private static void MarkMentions(DependencyObject? part, List<string> mentions)
    {
        switch (part)
        {
            case TextBlock block:
                foreach (var name in mentions)
                {
                    var marks = new TextHighlighter { Foreground = Ui.AccentText, Background = Ui.Transparent };
                    for (var at = block.Text.IndexOf(name, StringComparison.Ordinal); at >= 0; at = block.Text.IndexOf(name, at + name.Length, StringComparison.Ordinal))
                        marks.Ranges.Add(new TextRange { StartIndex = at, Length = name.Length });
                    if (marks.Ranges.Count > 0) block.TextHighlighters.Add(marks);
                }
                break;
            case Panel panel:
                foreach (var child in panel.Children) MarkMentions(child, mentions);
                break;
            case Border border:
                MarkMentions(border.Child, mentions);
                break;
        }
    }

    private async Task Delete(Comment comment)
    {
        if (!await shell.Confirm("Delete this comment?", "It goes for everyone in the project.", "Delete")) return;
        Model.DeleteComment(comment);
        if (editing == comment.Id) Put("", null);
    }

    /// Puts a text in the field: a draft, a comment to edit, or nothing.
    private void Put(string text, string? comment)
    {
        editing = comment;
        box.Text = text;
        box.SelectionStart = box.Text.Length;
        Suggest(new());
        Keep();
        ShowButtons();
    }

    private void Keep()
    {
        if (task is null) return;
        if (box.Text.Length == 0 && editing is null) drafts.Remove(task.Id);
        else drafts[task.Id] = new(Written, editing);
    }

    private void ShowButtons()
    {
        var hasText = !string.IsNullOrWhiteSpace(box.Text);
        send.Content = editing is null ? "Comment" : "Save";
        send.IsEnabled = hasText;
        send.Visibility = hasText || editing is not null ? Visibility.Visible : Visibility.Collapsed;
        cancel.Visibility = editing is null ? Visibility.Collapsed : Visibility.Visible;
    }

    private void Typed()
    {
        Keep();
        ShowButtons();
        if (task is null || box.FocusState == FocusState.Unfocused) return;
        var before = box.Text[..Math.Min(box.SelectionStart, box.Text.Length)].Replace('\r', '\n');
        Suggest(before.Contains('@') ? Model.MentionChoices(task.ProjectId, before) : new());
    }

    private void Send()
    {
        if (task is null || string.IsNullOrWhiteSpace(box.Text)) return;
        if (Model.SendComment(task.Id, editing, Written)) Put("", null);
    }

    private void Suggest(MentionChoices next)
    {
        found = next;
        chosen = 0;
        ShowChoices();
    }

    private void ShowChoices()
    {
        choices.Children.Clear();
        for (var index = 0; index < found.People.Count; index++)
        {
            var member = found.People[index];
            var row = Ui.Subtle(Ui.Row(8, PersonParts.Picture(member, 20), Ui.Text(member.Name)), () => Choose(member)).Id("comment-mention", member.Name);
            row.Tag = member;
            if (index == chosen) row.Background = Ui.SubtleSecondary;
            choices.Children.Add(row);
        }
        choices.Visibility = found.People.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void Choose(Member member)
    {
        var caret = Math.Min(box.SelectionStart, box.Text.Length);
        var from = Math.Max(0, caret - found.Typed.Length);
        var name = $"@{member.Name} ";
        box.Text = box.Text[..from] + name + box.Text[caret..];
        box.SelectionStart = from + name.Length;
        Suggest(new());
        box.Focus(FocusState.Programmatic);
    }

    /// The keys that send, cancel, and go through the list of people.
    private bool Takes(VirtualKey key)
    {
        var isControl = Microsoft.UI.Input.InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
        if (key == VirtualKey.Enter && isControl)
        {
            Send();
            return true;
        }
        var count = found.People.Count;
        if (key == VirtualKey.Escape && (count > 0 || editing is not null))
        {
            if (count > 0) Suggest(new());
            else Put("", null);
            return true;
        }
        if (count == 0) return false;
        switch (key)
        {
            case VirtualKey.Down: chosen = (chosen + 1) % count; break;
            case VirtualKey.Up: chosen = (chosen + count - 1) % count; break;
            case VirtualKey.Enter or VirtualKey.Tab: Choose(found.People[chosen]); return true;
            default: return false;
        }
        ShowChoices();
        return true;
    }
}
