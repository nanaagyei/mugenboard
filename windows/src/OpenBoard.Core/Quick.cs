using System.Text;

namespace OpenBoard.Core;

/// What a word of a quick add line was read as.
public sealed record QuickPiece
{
    /// In UTF-8 bytes, as the core counts; `QuickAdd.Word` finds it in the line.
    public int Start { get; init; }
    public int End { get; init; }
    public string Kind { get; init; } = "";
    public string Value { get; init; } = "";

    public bool IsUnknown => Kind.StartsWith("unknown", StringComparison.Ordinal);
    public bool IsChip => Kind != "title" && !IsUnknown;

    public string Label => Kind switch
    {
        "project" => $"Project {Value}",
        "priority" => $"Priority {Value}",
        "label" => $"Label {Value}",
        "due" => $"Due {Day.Label(Value)}",
        _ => Value,
    };
}

public sealed record QuickDraft
{
    public string Title { get; init; } = "";
    public string? Project { get; init; }
    public string? Priority { get; init; }
    public List<string> Labels { get; init; } = new();
    public string? Due { get; init; }
    public List<QuickPiece> Pieces { get; init; } = new();
    /// The projects there are, to name them when none was chosen.
    public List<string> Keys { get; init; } = new();
    /// The day "tomorrow" was counted from.
    public string Day { get; init; } = "";
}

/// One line that becomes a work item. The core reads it; this keeps the words that were turned back
/// into text, and says what Enter will do.
public sealed class QuickAdd(AppModel model)
{
    private readonly List<(int Start, string Word)> kept = new();

    public string Line { get; private set; } = "";
    public QuickDraft? Draft { get; private set; }
    public string? Problem { get; private set; }

    public void Read(string line)
    {
        Line = line;
        // A word that moved or changed is a new word.
        kept.RemoveAll(item => !IsAt(item.Start, item.Word));
        Problem = null;
        try { Draft = model.Store.QuickRead(line, Literal); }
        catch (CoreException error)
        {
            Draft = null;
            Problem = error.UserMessage;
        }
    }

    /// Turns a chip back into a word of the title.
    public void Keep(QuickPiece piece)
    {
        var bytes = Encoding.UTF8.GetBytes(Line);
        kept.Add((Encoding.UTF8.GetCharCount(bytes, 0, piece.Start), Word(piece)));
        Read(Line);
    }

    public string Word(QuickPiece piece) => Encoding.UTF8.GetString(Encoding.UTF8.GetBytes(Line), piece.Start, piece.End - piece.Start);

    public string Hint
    {
        get
        {
            if (Problem is not null) return Problem;
            if (Draft is not { } draft) return "";
            if (draft.Project is { } key) return $"Enter adds to {key} · To Do";
            return draft.Keys.Count == 0 ? "Create a project first." : $"Choose a project with #KEY ({string.Join(", ", draft.Keys)})";
        }
    }

    public string? Unrecognized
    {
        get
        {
            var words = Draft?.Pieces.Where(piece => piece.IsUnknown).Select(piece => piece.Value).ToList();
            return words is { Count: > 0 } ? $"Unrecognized, kept in title: {string.Join(' ', words)}" : null;
        }
    }

    /// Saves what is shown. When it can't, `Hint` says why and the line stays.
    public bool Add()
    {
        if (Draft is not { } draft) return false;
        try { model.Store.QuickAdd(Line, draft.Day, Literal, model.NewTasksGoOnTop); }
        catch (CoreException error)
        {
            Problem = error.UserMessage;
            return false;
        }
        model.ReloadTasks();
        return true;
    }

    private int[] Literal => kept.Select(item => Encoding.UTF8.GetByteCount(Line.AsSpan(0, item.Start))).ToArray();

    private bool IsAt(int start, string word)
    {
        var end = start + word.Length;
        return end <= Line.Length && Line.AsSpan(start, word.Length).SequenceEqual(word) && (end == Line.Length || char.IsWhiteSpace(Line[end]));
    }
}

/// The shortcut that opens Quick Add from any app. Off until the person picks one: it takes the keys
/// away from every other program.
public enum QuickAddShortcut { Off, CtrlShiftSpace, CtrlAltSpace, CtrlAltT }

public sealed partial class AppModel
{
    public event Action? QuickAddAsked;

    public void BeginQuickAdd() => QuickAddAsked?.Invoke();
}
