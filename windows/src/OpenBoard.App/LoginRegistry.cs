using Microsoft.Win32;
using OpenBoard.Core;

namespace OpenBoard.App;

/// This person's own list of programs that start with Windows, so it needs no administrator.
internal sealed class LoginRegistry : ILoginEntry
{
    private const string Run = @"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where Windows' own Settings and Task Manager note what the person turned off. Only read here.
    private const string Approved = @"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    private const string Name = "Mugen";

    public string? Command => Read(Run)?.ToString();

    public byte[]? Approval => Read(Approved) as byte[];

    public bool Write(string command) => Change(key => key.SetValue(Name, command));

    public bool Delete() => Change(key => key.DeleteValue(Name, throwOnMissingValue: false));

    private static object? Read(string path)
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(path);
            return key?.GetValue(Name);
        }
        catch (Exception error) when (IsRefusal(error))
        {
            return null;
        }
    }

    private static bool Change(Action<RegistryKey> change)
    {
        try
        {
            using var key = Registry.CurrentUser.CreateSubKey(Run);
            change(key);
            return true;
        }
        catch (Exception error) when (IsRefusal(error))
        {
            return false;
        }
    }

    private static bool IsRefusal(Exception error) => error is UnauthorizedAccessException or System.Security.SecurityException or IOException;
}
