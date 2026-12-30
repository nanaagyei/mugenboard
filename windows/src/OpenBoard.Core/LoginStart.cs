namespace OpenBoard.Core;

public enum LoginState
{
    Off,
    On,
    /// Mugen is on the list, but the person turned it off in Windows.
    TurnedOff,
    /// Another program has the entry.
    Taken,
}

/// Mugen's entry in the list of programs Windows starts for this person.
public interface ILoginEntry
{
    /// The command Windows runs, if there is an entry.
    string? Command { get; }
    /// What Windows notes about the entry when the person turns it on or off there.
    byte[]? Approval { get; }
    bool Write(string command);
    bool Delete();
}

/// Stands in for the registry in tests.
public sealed class MemoryLoginEntry : ILoginEntry
{
    public string? Command { get; set; }
    public byte[]? Approval { get; init; }
    public bool Refuses { get; init; }

    public bool Write(string command)
    {
        if (!Refuses) Command = command;
        return !Refuses;
    }

    public bool Delete()
    {
        if (!Refuses) Command = null;
        return !Refuses;
    }
}

/// Starts Mugen with Windows. The entry itself is the setting, so it can't say something else than
/// what will happen. An entry of another program is never changed.
public sealed class LoginStart(ILoginEntry entry, string program, Func<string, bool> exists)
{
    private const string Background = "--background";

    private string Command => $"\"{program}\" {Background}";

    public static bool IsBackground(IEnumerable<string> arguments) => arguments.Contains(Background);

    public LoginState State => entry.Command switch
    {
        null => LoginState.Off,
        var command when !IsMugen(command) => LoginState.Taken,
        var command when !IsThis(command) => LoginState.Off,
        // Windows writes an odd number first when it is turned off.
        _ => entry.Approval is [var first, ..] && first % 2 == 1 ? LoginState.TurnedOff : LoginState.On,
    };

    /// Also takes over from another copy of Mugen: the person asked for this one.
    public bool TurnOn() => State != LoginState.Taken && entry.Write(Command);

    public bool TurnOff() => State switch
    {
        LoginState.Taken => false,
        LoginState.Off => true,
        _ => entry.Delete(),
    };

    /// Mugen has no installer, so a new version may be in another folder. Goes there only once the old
    /// one is gone, and never adds an entry.
    public void Renew()
    {
        if (entry.Command is { } command && IsMugen(command) && !IsThis(command) && Program(command) is { } old && !exists(old)) entry.Write(Command);
    }

    private bool IsThis(string command) => string.Equals(Program(command), program, StringComparison.OrdinalIgnoreCase);

    /// The name alone isn't enough: a well-known game engine is called mugen.exe too.
    private static bool IsMugen(string command) => command.EndsWith(Background, StringComparison.Ordinal)
        && string.Equals(Program(command)?.Split('\\', '/')[^1], "Mugen.exe", StringComparison.OrdinalIgnoreCase);

    private static string? Program(string command)
    {
        var text = command.Trim();
        if (text.StartsWith('"')) return text.IndexOf('"', 1) is > 1 and var end ? text[1..end] : null;
        return text.Split(' ')[0] is { Length: > 0 } first ? first : null;
    }
}
