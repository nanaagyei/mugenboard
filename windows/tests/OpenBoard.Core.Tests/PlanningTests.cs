using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class PlanningTests
{
    [Fact]
    public async Task NoProviderOrPreviewCannotWrite()
    {
        using var temp = new TempStore();
        var store = temp.Store;
        var project = store.CreateProject("Web").Id;
        var choices = await store.RunAsync<HelperChoice[]>("ai_helpers", new { project });
        Assert.Equal(5, choices.Length);
        Assert.Equal("break", choices[0].Kind);
        await Assert.ThrowsAsync<CoreException>(() => store.RunAsync<PlanPreview>("ai_plan", new { project, provider = "", kind = "draft", source = "", input = "line" }));
        await Assert.ThrowsAsync<CoreException>(() => store.RunAsync<string>("ai_plan_add", new { token = "", rows = Array.Empty<PlanRow>() }));
        await Assert.ThrowsAsync<CoreException>(() => store.RunAsync<bool>("ai_plan_undo", new { token = "" }));
    }
}
