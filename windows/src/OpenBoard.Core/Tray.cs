using System.Globalization;

namespace OpenBoard.Core;

/// One work item in the menu of the icon beside the clock.
public sealed record TrayTask(string Id, string Text);

/// What that menu says about today: what is late, what is due, and how many more there are.
public sealed record TrayMenu(IReadOnlyList<TrayTask> Late, IReadOnlyList<TrayTask> Today, int More)
{
    public const int Longest = 10;
    public const int LongestTitle = 60;

    /// Every project's. In a shared one, what is assigned to someone else is theirs to think of.
    public static TrayMenu Of(AppModel model)
    {
        var due = model.Projects.SelectMany(project => model.TasksFor(project.Id))
            .Where(task => task.Status != TaskStatus.Done && task.DueDate is { } day && string.CompareOrdinal(day, Day.Today) <= 0
                && model.AssigneeOf(task) is not { IsMe: false })
            .OrderBy(task => task.DueDate, StringComparer.Ordinal).ThenByDescending(task => task.Priority)
            .ToList();
        var shown = due.Take(Longest).ToLookup(task => Day.IsOverdue(task.DueDate!), task => new TrayTask(task.Id, Text(model.Identifier(task), task.Title)));
        return new TrayMenu(shown[true].ToList(), shown[false].ToList(), Math.Max(0, due.Count - Longest));
    }

    /// As Windows' menus want it: "&" would underline the next letter, and a tab starts another column.
    public static string Text(string identifier, string title)
    {
        var words = string.Join(' ', title.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries));
        if (words.Length == 0) words = "Untitled";
        // Counted as people see them, so a cut never leaves half a character.
        var letters = new StringInfo(words);
        if (letters.LengthInTextElements > LongestTitle) words = letters.SubstringByTextElements(0, LongestTitle - 1).TrimEnd() + "…";
        return $"{identifier}  {words.Replace("&", "&&")}";
    }
}

public enum StartAs { Window, Minimized, Tray }

public static class TrayRules
{
    /// Without its icon nobody could reach a hidden Mugen, so then closing the window quits.
    public static bool HidesOnClose(bool iconShown, bool quitting) => iconShown && !quitting;

    /// Started by Windows, Mugen stays out of the way.
    public static StartAs Start(bool background, bool iconShown) =>
        !background ? StartAs.Window : iconShown ? StartAs.Tray : StartAs.Minimized;
}
