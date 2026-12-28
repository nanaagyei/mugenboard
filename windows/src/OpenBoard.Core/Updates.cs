namespace OpenBoard.Core;

public enum UpdatePermission { NotAsked, Yes, No }

/// A release that is newer than this one.
public sealed record NewVersion
{
    public string Version { get; init; } = "";
    /// What's new, in Markdown.
    public string Notes { get; init; } = "";
    /// The page to download it from.
    public string Page { get; init; } = "";
    /// The person put it away: it shows in Settings only.
    public bool IsHidden { get; init; }
}

public sealed record UpdateState
{
    /// Empty for a build from source.
    public string Current { get; init; } = "";
    public UpdatePermission Permission { get; init; }
    public NewVersion? NewVersion { get; init; }
    /// When GitHub was last asked, in milliseconds, or 0.
    public long CheckedAt { get; init; }

    /// What Settings says about it.
    public string Line => NewVersion is { } found ? $"This is {Current}. Mugen {found.Version} is available."
        : CheckedAt > 0 ? $"This is {Current}, the latest when last checked."
        : $"This is Mugen {Current}.";
}

/// Whether a newer Mugen is out. The core asks GitHub, once a day and only after a yes; a build from
/// source has no version to compare and shows nothing.
public sealed partial class AppModel
{
    public const string UpdateQuestion = "Once a day, Mugen can ask GitHub if there’s a new version. It says nothing about you.";

    private UpdateState update = new();
    public UpdateState Update { get => update; set => Set(ref update, value); }

    private NewVersion? versionBeingRead;
    /// The new version whose notes are open.
    public NewVersion? VersionBeingRead
    {
        get => versionBeingRead;
        set { if (Set(ref versionBeingRead, value) && value is not null) Opened(Presentation.WhatsNew); }
    }

    /// The sidebar asks once whether Mugen may look.
    public bool AsksAboutUpdates => Update.Current.Length > 0 && Update.Permission == UpdatePermission.NotAsked;

    /// The version the sidebar tells about, until the person puts it away.
    public NewVersion? NewVersion => Update.NewVersion is { IsHidden: false } found ? found : null;

    public void ReloadUpdate() => Update = Attempt(() => Store.UpdateState()) ?? Update;

    /// Asked now and then: looks when it may and a day has passed. Being offline is nobody's business.
    public async Task LookForUpdate()
    {
        if (isCheckingForUpdate || Attempt(() => Store.UpdateCheckIsDue()) != true) return;
        await CheckForUpdate();
    }

    public async Task AllowUpdateChecks(bool allowed)
    {
        Attempt(() => { Store.AllowUpdateChecks(allowed); });
        ReloadUpdate();
        if (allowed) await LookForUpdate();
    }

    private bool isCheckingForUpdate;

    /// Asks now, and answers what went wrong.
    public async Task<string?> CheckForUpdate()
    {
        if (isCheckingForUpdate) return null;
        isCheckingForUpdate = true;
        try
        {
            Update = await Store.RunAsync<UpdateState>("check_for_update");
            return null;
        }
        catch (Exception error) when (error is CoreException or ObjectDisposedException)
        {
            return error.Message;
        }
        finally
        {
            isCheckingForUpdate = false;
        }
    }

    public void HideNewVersion()
    {
        if (NewVersion is not { } found) return;
        Attempt(() => { Store.HideUpdate(found.Version); });
        ReloadUpdate();
    }
}
