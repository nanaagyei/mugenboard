using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class UpdateTests
{
    [Fact]
    public async Task TheSidebarAsksThenTellsAboutTheNewVersion()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        // Nothing to compare: nothing shows and nobody is asked.
        Assert.Equal("", model.Update.Current);
        Assert.False(model.AsksAboutUpdates);
        // A release runs these tests on a core that has a version, and that one would ask GitHub.
        if (temp.Store.UpdateState().Current == "") Assert.Contains("built from source", await model.CheckForUpdate());

        model.Update = new() { Current = "0.3.0" };
        Assert.True(model.AsksAboutUpdates);
        Assert.Equal("This is Mugen 0.3.0.", model.Update.Line);
        var found = new NewVersion { Version = "0.4.0" };
        model.Update = new() { Current = "0.3.0", Permission = UpdatePermission.Yes, NewVersion = found };
        Assert.False(model.AsksAboutUpdates);
        Assert.Equal("0.4.0", model.NewVersion?.Version);
        Assert.Equal("This is 0.3.0. Mugen 0.4.0 is available.", model.Update.Line);
        model.Update = model.Update with { NewVersion = found with { IsHidden = true } };
        Assert.Null(model.NewVersion);

        await model.AllowUpdateChecks(false);
        Assert.Equal(UpdatePermission.No, temp.Store.UpdateState().Permission);
        Assert.False(temp.Store.UpdateCheckIsDue());
    }

    [Fact]
    public void WhatsNewIsOneOfTheThingsOpenOverTheWindow()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        model.VersionBeingRead = new() { Version = "0.4.0" };
        Assert.Equal(Presentation.WhatsNew, model.OpenPresentation);
        model.IsSearching = true;
        Assert.Null(model.VersionBeingRead);
    }
}
