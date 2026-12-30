namespace OpenBoard.Core;

/// The person's limits for a week, which begins on Monday. Null for none.
public sealed record UsageLimits(long? Tokens, long? Hours);

/// What one project, agent, or model used in a week.
public sealed record UsageLine
{
    public string Name { get; init; } = "";
    public string Words { get; init; } = "";
}

/// What agents and planning helpers used in a week. The core counts, and has the words for it.
public sealed record AgentUsage
{
    public List<UsageLine> ByProject { get; init; } = new();
    public List<UsageLine> BySource { get; init; } = new();
    public UsageLimits Limits { get; init; } = new(null, null);
    public string TokenWords { get; init; } = "";
    public string HourWords { get; init; } = "";
    /// What the numbers leave out. May be empty.
    public string Note { get; init; } = "";

    /// How far the limits are used up, or that there are none.
    public string LimitsText =>
        string.Join(" · ", new[] { TokenWords, HourWords }.Where(words => words.Length > 0)) is { Length: > 0 } words ? words : "No weekly limits";
}

public sealed partial class AppModel
{
    private bool isSettingUsageLimits;
    public bool IsSettingUsageLimits
    {
        get => isSettingUsageLimits;
        set { if (Set(ref isSettingUsageLimits, value) && value) Opened(Presentation.UsageLimits); }
    }

    /// A weekly limit is close, or reached.
    public event Action<string>? UsageTold;

    /// This week's. Throws when the core can't read it.
    public AgentUsage Usage() => Store.AgentUsage();

    /// Throws when the core refuses a limit.
    public void SetUsageLimits(UsageLimits limits)
    {
        Store.SetAgentUsageLimits(limits);
        Agents.Revise();
    }

    /// The window asks once a minute; the core tells each once.
    public void TellUsage()
    {
        if (UsageTold is null) return;
        foreach (var words in Attempt(() => Store.AgentUsageToTell()) ?? new()) UsageTold.Invoke(words);
    }
}
