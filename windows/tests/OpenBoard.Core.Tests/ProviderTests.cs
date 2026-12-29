using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class ProviderTests
{
    [Fact]
    public async Task ProviderJobsKeepSecretsOutOfErrors()
    {
        using var temp = new TempStore();
        Assert.Empty(await temp.Store.RunAsync<AiProvider[]>("ai_providers"));
        var error = await Assert.ThrowsAsync<CoreException>(() => temp.Store.RunAsync<string[]>("ai_test",
            new { name = "http://public.invalid", key = "hidden-key" }));
        Assert.DoesNotContain("hidden-key", error.Message);
    }
}
