using System.Text.RegularExpressions;
using Microsoft.Win32;

namespace OpenBoard.App;

/// Makes Windows open `mugen://` links with this copy of Mugen, for this person only, so it needs no
/// administrator. Mugen has no installer: it does this when it starts, and Settings turns it off.
internal static partial class LinkScheme
{
    private const string Key = @"Software\Classes\mugen";
    private const string CommandKey = Key + @"\shell\open\command";

    private static string Command => $"\"{Environment.ProcessPath}\" \"%1\"";

    [GeneratedRegex("^\"([^\"]+)\"")]
    private static partial Regex Program();

    private static string? Registered()
    {
        using var key = Registry.CurrentUser.OpenSubKey(CommandKey);
        return key?.GetValue("") as string;
    }

    public static bool IsOurs() => string.Equals(Registered(), Command, StringComparison.OrdinalIgnoreCase);

    /// Leaves another program that is still there alone: Settings can take the links over.
    public static void RegisterIfFree()
    {
        if (Registered() is { } other && Program().Match(other) is { Success: true } found && File.Exists(found.Groups[1].Value)) return;
        Register();
    }

    public static bool Register() => Write(() =>
    {
        using var scheme = Registry.CurrentUser.CreateSubKey(Key);
        scheme.SetValue("", "URL:Mugen");
        scheme.SetValue("URL Protocol", "");
        using var command = Registry.CurrentUser.CreateSubKey(CommandKey);
        command.SetValue("", Command);
    });

    public static bool Remove() => !IsOurs() || Write(() => Registry.CurrentUser.DeleteSubKeyTree(Key, throwOnMissingSubKey: false));

    private static bool Write(Action change)
    {
        try
        {
            change();
            return true;
        }
        catch (Exception error) when (error is UnauthorizedAccessException or System.Security.SecurityException or IOException)
        {
            return false;
        }
    }
}
