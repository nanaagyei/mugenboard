using System.Runtime.CompilerServices;
using System.Text.RegularExpressions;
using Xunit;

namespace OpenBoard.Core.Tests;

public class ShortcutTests
{
    /// Two commands with one shortcut: only one of them would ever run. The table is in the app, which these
    /// tests can't load, so this reads its code.
    [Fact]
    public void EveryShortcutBelongsToOneCommand()
    {
        var code = File.ReadAllText(Path.Combine(Path.GetDirectoryName(Here())!, "../../src/OpenBoard.App/Commands.cs"));
        var shortcuts = Regex.Matches(code, @"\b(VirtualKey\.\w+|OpenBracket|CloseBracket|Comma|Slash), *(None|Alt|Ctrl\w*)\b")
            .Select(match => $"{match.Groups[1].Value} {match.Groups[2].Value}")
            .Where(shortcut => shortcut != "VirtualKey.None None")
            .ToList();
        Assert.True(shortcuts.Count > 60, $"Only {shortcuts.Count} shortcuts were found in the table");
        Assert.Empty(shortcuts.GroupBy(shortcut => shortcut).Where(group => group.Count() > 1).Select(group => group.Key));
    }

    private static string Here([CallerFilePath] string path = "") => path;
}
