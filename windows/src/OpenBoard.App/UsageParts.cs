using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

/// What agents and planning helpers used this week, on the Agents page, and the dialog with the weekly
/// limits. The core counts, and has the words for it.
internal static class UsageParts
{
    public const string Glyph = "\uE823";

    public static Border Block(AppModel model, AgentUsage? usage, string problem)
    {
        var list = Ui.Column(8, Ui.Row(8, Ui.Icon(Glyph, 14, Ui.TextSecondary), Ui.BodyStrong("This Week").Id("agents-usage")));
        if (usage is null)
        {
            list.Children.Add(AgentParts.Problem(problem));
            return Ui.Card(list);
        }
        list.Children.Add(Ui.Columns("*,auto",
            Ui.Text(usage.LimitsText, 14, Microsoft.UI.Text.FontWeights.SemiBold, wrap: true).Id("usage-status").Align(vertical: VerticalAlignment.Center),
            Ui.Button("Weekly Limits…", () => model.IsSettingUsageLimits = true).Id("usage-limits").Margin(12, 0, 0, 0)));
        if (usage.ByProject.Count == 0)
        {
            list.Children.Add(Ui.Text("Nothing used since Monday.", 13, null, Ui.TextSecondary));
            return Ui.Card(list);
        }
        list.Children.Add(Ui.Columns("*,*", Lines("By project", usage.ByProject).Margin(0, 0, 12, 0), Lines("By agent and model", usage.BySource).Margin(12, 0, 0, 0)));
        if (usage.Note.Length > 0) list.Children.Add(Ui.Text(usage.Note, 12, null, Ui.TextSecondary, wrap: true));
        return Ui.Card(list);
    }

    private static StackPanel Lines(string title, List<UsageLine> lines)
    {
        var list = Ui.Column(6, Ui.Caption(title));
        foreach (var line in lines)
            list.Children.Add(Ui.Column(0, Ui.BodyStrong(line.Name).Tip(line.Name), Ui.Text(line.Words, 12, null, Ui.TextSecondary, wrap: true)));
        return list;
    }

    public static ContentDialog Limits(AppModel model)
    {
        var problem = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        var now = new UsageLimits(null, null);
        try { now = model.Usage().Limits; }
        catch (CoreException error) { problem.Content = AgentParts.Problem(error.UserMessage); }
        // Empty is no limit, and what is out of range is refused by the core, in words.
        NumberBox Number(string label, long? value, string id) => new NumberBox
        {
            Header = label, Value = value ?? double.NaN, PlaceholderText = "No limit",
        }.Id(id, label);
        var tokens = Number("Tokens for planning helpers", now.Tokens, "usage-limit-tokens");
        var hours = Number("Hours for the agents’ queue", now.Hours, "usage-limit-hours");
        var content = Ui.Column(12, tokens, hours,
            Ui.Text("Mugen tells you at 80%. At 100% it sends nothing more to a provider with a key, and pauses the queue. Agents at work go on. A week begins on Monday.",
                12, null, Ui.TextSecondary, wrap: true), problem);
        content.Width = 380;
        var dialog = new ContentDialog
        {
            Title = "Weekly Limits", Content = content, PrimaryButtonText = "Save", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Primary,
        }.Id("usage-limits-dialog");
        dialog.PrimaryButtonClick += (_, e) =>
        {
            static long? Of(NumberBox box) => double.IsNaN(box.Value) ? null : (long)Math.Round(box.Value);
            try { model.SetUsageLimits(new UsageLimits(Of(tokens), Of(hours))); }
            catch (CoreException error)
            {
                e.Cancel = true;
                problem.Content = AgentParts.Problem(error.UserMessage);
            }
        };
        return dialog;
    }
}
