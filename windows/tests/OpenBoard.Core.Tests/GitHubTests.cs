using System.Diagnostics;
using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

/// Against the real core. The ones that talk to GitHub need `OPENBOARD_GITHUB=http://127.0.0.1:PORT`
/// (and `OPENBOARD_SECRETS=file`) set before the tests start, and a debug build of the core, the only
/// one that listens to it; they start `tests/github/server.py` there. Without it they do nothing.
public class GitHubTests
{
    private sealed class StandIn : IDisposable
    {
        private readonly Process server;
        private readonly string folder;

        private StandIn(Process server, string folder) => (this.server, this.folder) = (server, folder);

        public static StandIn? Start(TempStore temp)
        {
            if (Environment.GetEnvironmentVariable("OPENBOARD_GITHUB") is not { Length: > 0 } url) return null;
            var root = new DirectoryInfo(AppContext.BaseDirectory);
            while (root is not null && !File.Exists(Path.Combine(root.FullName, "tests", "github", "server.py"))) root = root.Parent;
            Assert.NotNull(root);
            var folder = Directory.CreateDirectory(Path.Combine(temp.Folder, "github")).FullName;
            var start = new ProcessStartInfo(OperatingSystem.IsWindows() ? "python" : "python3") { UseShellExecute = false };
            foreach (var word in new[] { Path.Combine(root.FullName, "tests", "github", "server.py"), new Uri(url).Port.ToString(), folder })
                start.ArgumentList.Add(word);
            var standIn = new StandIn(Process.Start(start)!, folder);
            using var client = new HttpClient();
            for (var tries = 0; ; tries++)
            {
                try
                {
                    client.GetStringAsync(url + "/user").GetAwaiter().GetResult();
                    return standIn;
                }
                catch (HttpRequestException) when (tries < 100) { Thread.Sleep(100); }
            }
        }

        public string Mode { set => File.WriteAllText(Path.Combine(folder, "mode"), value); }
        public string Pulls { set => File.WriteAllText(Path.Combine(folder, "pulls.json"), value); }

        public void Dispose()
        {
            server.Kill();
            server.WaitForExit();
            server.Dispose();
        }
    }

    private static async Task Until(Func<bool> done)
    {
        var clock = Stopwatch.StartNew();
        while (!done())
        {
            Assert.True(clock.Elapsed < TimeSpan.FromSeconds(20), "it never came");
            await Task.Delay(50);
        }
    }

    [Fact]
    public async Task SignsInLinksImportsAndSyncs()
    {
        using var temp = new TempStore();
        using var github = StandIn.Start(temp);
        if (github is null) return;
        var model = temp.Model();
        var project = temp.Store.CreateProject("Website");
        model.Reload();
        var hub = model.GitHub;
        await hub.LoadAccount();
        Assert.Equal((true, false), (hub.Account.IsDone, hub.IsSignedIn));
        Assert.Null(hub.Account.Problem);

        // Closing the dialog stops the waiting; asking again starts over.
        github.Mode = "pending";
        var waiting = hub.Connect();
        await Until(() => hub.SignIn?.Code is not null);
        Assert.Equal("WDJB-MJHT", hub.SignIn!.Code!.Code);
        hub.CancelSignIn();
        await waiting;
        Assert.Null(hub.SignIn);
        github.Mode = "expired";
        await hub.Connect();
        Assert.NotEqual("", hub.SignIn!.Problem!.Message);
        Assert.DoesNotContain("mugen github", hub.SignIn.Problem.Message);
        github.Mode = "pending";
        waiting = hub.Connect();
        await Until(() => hub.SignIn?.Code is not null);
        github.Mode = "ok";
        await waiting;
        Assert.Null(hub.SignIn);
        Assert.Equal("ama", hub.Account.Value!.Login);

        await hub.LoadRepositories();
        Assert.True(hub.Repositories.Value!.Single(one => one.Name == "ama/clinic-app").IsPrivate);
        await hub.Link(project.Id, "ama/site");
        model.Reload();
        Assert.Equal("ama/site", model.GitHubLinkOf(project.Id)!.Repository);

        await hub.LoadPreview(project.Id);
        var issues = hub.Preview.Value!.Issues;
        var choice = new IssueChoice { Label = "bug" };
        Assert.Equal(3, choice.Chosen(issues).Count);
        choice.Tick(choice.Shown(issues)[0].Number, false);
        Assert.Equal(2, await hub.Import(project.Id, choice.Chosen(issues).Select(issue => issue.Number)));
        model.Destination = Destination.Project(project.Id);
        Assert.Equal(2, model.Tasks.Count);
        Assert.All(model.Tasks, task => Assert.StartsWith("#", model.GitHubOf(task)!.Chip));
        Assert.Equal(new[] { "Everything is the same on both sides." }, await model.SyncGitHub(project));

        // A repository becomes a project of its own, unless one follows it already.
        var made = await hub.AddProject("ama/handbook");
        model.Reload();
        Assert.Equal(("handbook", "ama/handbook"), (model.ProjectWithId(made)!.Name, model.GitHubLinkOf(made)!.Repository));
        await Assert.ThrowsAsync<CoreException>(() => hub.AddProject("ama/site"));
        Assert.Single(model.Projects, one => one.Name == "site" || one.Id == project.Id);

        // An item made here becomes an issue once.
        var own = model.Store.CreateTask(model.BoardLanes[0].Id, "Write the about page", false);
        model.Reload();
        Assert.True(model.CanCreateGitHubIssue(own));
        await model.CreateGitHubIssue(own);
        Assert.Equal("#9", model.GitHubOf(own)!.Issue);
        Assert.False(model.CanCreateGitHubIssue(own));

        // A pull request that names the issue shows on the item, however far it is.
        github.Pulls = """
            [{"number": 31, "title": "About page", "html_url": "https://github.com/ama/site/pull/31", "state": "open",
              "draft": true, "body": "Fixes #9", "merged_at": null, "updated_at": "2030-01-01T00:00:00Z",
              "head": {"ref": "about", "repo": {"full_name": "ama/site"}}, "base": {"ref": "main"}}]
            """;
        await model.SyncGitHub(project);
        Assert.Equal("#9 · Draft", model.GitHubOf(own)!.Chip);

        // Everything comes in, and nothing is redrawn when a reload finds the same.
        hub.SetAddsNew(project.Id, true);
        await model.SyncGitHub(project);
        Assert.Equal(9, model.Tasks.Count);
        Assert.True(model.GitHubLinkOf(project.Id)!.AddsNew);
        var revision = hub.Revision;
        model.Reload();
        Assert.Equal(revision, hub.Revision);

        // Taking what someone has on GitHub asks; taking what nobody has doesn't.
        Assert.Null(model.ProblemSavingName("Ama"));
        var free = model.Tasks.Single(task => model.GitHubOf(task)!.Issue == "#3");
        model.AssignToMe(free);
        Assert.Null(model.Joining);
        await Until(() => model.GitHubOf(free)!.IsMine);
        Assert.Null(model.GitHubOf(free)!.PeopleChip(isMine: true));
        var held = model.Tasks.Single(task => model.GitHubOf(task)!.Issue == "#2");
        Assert.Equal("@kofi", model.GitHubOf(held)!.PeopleChip(isMine: false));
        model.AssignToMe(held);
        Assert.Equal("@kofi has this issue. Join them?", model.Joining!.Title);
        Assert.Null(model.Tasks.Single(task => task.Id == held.Id).AssigneeId);
        await Until(() => !hub.Busy.Contains(project.Id));
        model.Take(held, join: true);
        await Until(() => model.GitHubOf(held)!.IsMine);
        Assert.Equal("@kofi, @ama", model.GitHubOf(held)!.Names);
        Assert.Equal("@kofi", model.GitHubOf(held)!.PeopleChip(isMine: true));
        model.Joining = null;
        await Until(() => !hub.Busy.Contains(project.Id));

        // Words of one's own stay here until they are sent.
        hub.SetSendsAll(project.Id, false);
        model.Store.UpdateTask(model.Tasks.Single(task => task.Id == held.Id) with { Notes = "Ask Kofi first." });
        await model.SyncGitHub(project);
        Assert.True(model.GitHubOf(held)!.HasOwnWords);
        await model.UseGitHubWords(held);
        Assert.Equal(("Details.", false), (model.Tasks.Single(task => task.Id == held.Id).Notes, model.GitHubOf(held)!.HasOwnWords));

        // Out of reach: the project says so, with what would help.
        github.Mode = "lost";
        Assert.Null(await model.SyncGitHub(project));
        Assert.True(model.GitHubLinkOf(project.Id)!.Problem!.NeedsAccess);
        Assert.NotNull(model.ErrorMessage);

        await hub.Disconnect();
        Assert.False(hub.IsSignedIn);
        // Signed out, the project's dialog is the way on, not an error.
        model.ErrorMessage = null;
        Assert.Null(await model.SyncGitHub(project));
        Assert.Equal(Presentation.GitHub, model.OpenPresentation);
        Assert.Null(model.ErrorMessage);
        model.UnlinkGitHub(project);
        Assert.Null(model.GitHubLinkOf(project.Id));
    }

    [Fact]
    public async Task StartsWorkInAFolderOfItsOwn()
    {
        using var temp = new TempStore();
        // A space and some depth, as in a person's Documents.
        var repository = Directory.CreateDirectory(Path.Combine(temp.Folder, "My Work", "Clients", "Ama's site")).FullName;
        foreach (var words in new[] { "init -q", "-c user.name=Ama -c user.email=ama@example.com commit -q --allow-empty -m First" })
        {
            using var git = Process.Start(new ProcessStartInfo("git", words) { WorkingDirectory = repository })!;
            await git.WaitForExitAsync();
            Assert.Equal(0, git.ExitCode);
        }
        var model = temp.Model();
        var project = temp.Store.CreateProject("Website");
        model.Reload();
        model.Destination = Destination.Project(project.Id);
        var task = temp.Store.CreateTask(model.BoardLanes[0].Id, "Fix the header", false);
        model.Reload();
        Assert.False(model.CanStartWork(task));
        temp.Store.SetRepository(project.Id, repository);
        model.Reload();
        Assert.True(model.CanStartWork(task));

        var branch = model.GitHub.SuggestedBranch(task.Id);
        var folder = await model.GitHub.StartWork(task.Id, branch, offline: true);
        model.Reload();
        var found = model.GitHubOf(task)!;
        Assert.Equal((branch, folder, true), (found.Branch, found.Folder, found.HasFolder));
        Assert.Null(found.Chip);
        var moved = model.Tasks.Single();
        Assert.Equal(TaskStatus.Doing, moved.Status);
        Assert.False(model.CanStartWork(moved));

        // Git keeps its objects read-only, which a test's folder can't be deleted with.
        foreach (var file in Directory.EnumerateFiles(temp.Folder, "*", SearchOption.AllDirectories)) File.SetAttributes(file, FileAttributes.Normal);
    }

    [Theory]
    [InlineData(@"\\wsl$\Ubuntu\home\ama\site", true)]
    [InlineData("//WSL.localhost/Debian/srv", true)]
    [InlineData(@"C:\Work\wsl$\site", false)]
    [InlineData(@"\\server\share\site", false)]
    [InlineData("", false)]
    public void KnowsAFolderInsideWsl(string path, bool isInWsl) => Assert.Equal(isInWsl, RepositoryPath.IsInWsl(path));

    [Fact]
    public void OneDialogAtATime()
    {
        using var temp = new TempStore(seeded: true);
        var model = temp.Model();
        var project = model.Projects[0];
        model.ProjectBeingEdited = project;
        model.ShowGitHub(project);
        Assert.Equal((Presentation.GitHub, null), (model.OpenPresentation, model.ProjectBeingEdited));
        model.TaskStartingWork = temp.Store.Tasks(project.Id)[0];
        Assert.Equal((Presentation.StartWork, null), (model.OpenPresentation, model.GitHubProject));
        model.AddFromGitHub();
        Assert.Equal((Presentation.GitHub, null), (model.OpenPresentation, model.TaskStartingWork));
        model.ShowGitHub(project);
        Assert.Equal((Presentation.GitHub, false), (model.OpenPresentation, model.IsAddingFromGitHub));
        model.AddFromGitHub();
        Assert.Null(model.GitHubProject);
        model.SharingSheet = new SharingSheet.Guide();
        Assert.Equal((Presentation.Sharing, false), (model.OpenPresentation, model.IsAddingFromGitHub));
        model.AddFromGitHub();
        model.CloseAll();
        Assert.Null(model.OpenPresentation);
        Assert.StartsWith("https://github.com/", model.GitHub.AccessUrl);
    }
}
