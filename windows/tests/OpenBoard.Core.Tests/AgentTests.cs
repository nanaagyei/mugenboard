using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

/// Against the real core. No agent is started here: the UI tests do that, on Windows.
public class AgentTests
{
    private static string Missing => Path.Combine(Path.GetTempPath(), "mugen-no-such-agent.exe");

    /// A project with a Git folder and one item in To Do.
    private static (AppModel Model, Project Project, TaskItem Task) Desk(TempStore temp)
    {
        var site = Directory.CreateDirectory(Path.Combine(temp.Folder, "site")).FullName;
        foreach (var words in new[] { "init --quiet --initial-branch=main", "-c user.name=Test -c user.email=test@example.invalid commit --quiet --allow-empty -m Start" })
        {
            using var git = System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo("git", words) { WorkingDirectory = site })!;
            git.WaitForExit();
            Assert.Equal(0, git.ExitCode);
        }
        var project = temp.Store.CreateProject("Website");
        temp.Store.SetRepository(project.Id, site);
        var model = temp.Model();
        model.Destination = Destination.Project(project.Id);
        model.SetTaskStatus(TaskStatus.Todo, temp.Store.CreateTask(model.Lanes[0].Id, "Fix \"%PATH%\"", false));
        model.Reload();
        return (model, project, model.Tasks.Single());
    }

    [Fact]
    public void ProjectsUseTheDefaultOrAnAgentOfTheirOwn()
    {
        using var temp = new TempStore();
        var (model, project, _) = Desk(temp);
        var agents = model.Agents;
        Assert.Equal(new[] { "claude", "codex", "opencode", "gemini" }, agents.Profiles.Select(profile => profile.Id));
        Assert.Equal((null, "", false), (agents.DefaultId, agents.Terminal, agents.OffersStart));

        agents.Add(new AgentDraft { Name = "My Agent", Program = Missing, Open = "--go\r{brief}\r\r", Resume = "--again" });
        var own = agents.Profiles.Last();
        Assert.Equal(("my-agent", "My Agent"), (own.Id, agents.Name(own.Id)));
        Assert.Equal(new[] { "--go", "{brief}" }, own.Open);
        Assert.Throws<CoreException>(() => agents.Add(new AgentDraft { Name = "claude", Program = "x" }));

        agents.SetDefault("my-agent");
        Assert.Equal("my-agent", agents.Suggested(project.Id));
        agents.SetAgent(project.Id, "codex");
        Assert.Equal(("codex", "codex"), (agents.AgentOf(project.Id), agents.Suggested(project.Id)));
        agents.SetAgent(project.Id, null);
        Assert.Null(agents.AgentOf(project.Id));

        // A text box breaks lines its own way.
        agents.SetChecks(project.Id, "cargo test\rcargo fmt --check");
        Assert.Equal("cargo test\ncargo fmt --check", agents.Checks(project.Id));
        agents.SetBriefLines(project.Id, "Use tabs.");
        Assert.Equal("Use tabs.", agents.BriefLines(project.Id));

        agents.SetTerminal("alacritty -e");
        Assert.Equal("alacritty -e", new AgentsModel(temp.Store).Terminal);
        agents.SetDefault("nobody");
        Assert.NotNull(agents.Problem);
        agents.Remove(new AgentTool { Id = "my-agent" });
        Assert.Equal((null, null), (agents.Problem, agents.DefaultId));
    }

    [Fact]
    public async Task TheBriefIsShownAndAnAgentThatIsMissingStartsNothing()
    {
        using var temp = new TempStore();
        var (model, project, task) = Desk(temp);
        model.Agents.Add(new AgentDraft { Name = "Mine", Program = Missing });
        model.Agents.SetBriefLines(project.Id, "Use tabs.");
        Assert.True(model.CanStartAgent(task));
        var brief = await model.Agents.Brief(task.Id, "mine", "fix/1-path");
        Assert.Contains("Fix \"%PATH%\"", brief);
        Assert.Contains("Use tabs.", brief);
        await Assert.ThrowsAsync<CoreException>(() => model.Agents.Start(new AgentStart(task.Id, "mine", "fix/1-path", true, brief)));
        model.Reload();
        Assert.Empty(model.Agents.Runs);
        Assert.Equal(TaskStatus.Todo, model.Tasks.Single().Status);

        temp.Store.ClaimTask(task.Id, "codex");
        model.Reload();
        Assert.False(model.CanStartAgent(model.Tasks.Single()));
    }

    [Fact]
    public async Task MovingToInProgressOffersAnAgentOnlyWhenAskedTo()
    {
        using var temp = new TempStore();
        var (model, _, task) = Desk(temp);
        model.SetTaskStatus(TaskStatus.Doing, task);
        await Task.Delay(600);
        Assert.Null(model.OpenPresentation);

        model.SetTaskStatus(TaskStatus.Todo, model.Tasks.Single());
        model.Agents.SetOffersStart(true);
        model.SetTaskStatus(TaskStatus.Doing, model.Tasks.Single());
        for (var tries = 0; tries < 50 && model.OpenPresentation is null; tries++) await Task.Delay(100);
        Assert.Equal((Presentation.StartAgent, task.Id), (model.OpenPresentation, model.TaskStartingAgent?.Id));

        // One thing open at a time, and moving within In Progress asks nothing.
        model.IsManagingProjects = true;
        Assert.Null(model.TaskStartingAgent);
        model.CloseAll();
        model.SetTaskStatus(TaskStatus.Doing, model.Tasks.Single());
        await Task.Delay(600);
        Assert.Null(model.OpenPresentation);
    }

    [Fact]
    public void ACardShowsTheNewestRunWhileItSaysSomething()
    {
        var now = DateTimeOffset.UtcNow;
        AgentRun Run(string id, AgentRunState state, int minutes) => new()
        {
            Id = id, TaskId = "t", Agent = "claude", State = state, StartedAt = now.AddMinutes(-minutes).ToUnixTimeMilliseconds(),
        };
        var task = new TaskItem { Id = "t" };
        var working = Run("b", AgentRunState.Working, 135);
        Assert.Equal("b", AgentsModel.Current(new[] { Run("a", AgentRunState.Lost, 500), working }, task)?.Id);
        Assert.Null(AgentsModel.Current(new[] { working, Run("c", AgentRunState.Stopped, 5) }, task));
        // Another agent has the item by now.
        Assert.Null(AgentsModel.Current(new[] { working }, task with { Agent = "codex", AgentSession = AgentSession.Working }));

        Assert.Equal("claude · 2 h", working.Chip(now));
        Assert.Equal("claude · Ready for review · checks failed",
            (Run("d", AgentRunState.Review, 1) with { Checks = AgentCheckSummary.Failed }).Chip(now));
        Assert.Equal(new[] { "under a minute", "59 min", "1 h", "3 d" },
            new[] { 0.5, 59, 60, 4400 }.Select(minutes => AgentRun.Span(TimeSpan.FromMinutes(minutes))));
        Assert.Equal("5 min", (Run("e", AgentRunState.Review, 9) with { EndedAt = now.AddMinutes(-4).ToUnixTimeMilliseconds() }).Length(now));
        Assert.Null(Run("f", AgentRunState.Lost, 9).Length(now));
    }

    /// In the core's own words, as `agent_runs`, `agent_review`, and `agent_review_file` answer.
    [Fact]
    public void ReadsRunsAndReviews()
    {
        var run = Json.Read<AgentRun>("""
            {"id": "r", "task_id": "t", "agent": "claude", "state": "review", "branch": "fix/1", "folder": "", "started_at": 1000, "ended_at": null,
             "summary": "**Done**", "note": "", "gist": "Done", "is_running": false, "needs_you": true, "can_resume": true, "checks": "held"}
            """);
        Assert.Equal((AgentRunState.Review, AgentCheckSummary.Held, "Done", false), (run.State, run.Checks, run.Gist, run.HasFolder));
        var review = Json.Read<AgentReview>("""
            {"run_id": "r", "task_id": "t", "agent": "claude", "branch": "fix/1", "folder": "/x", "summary": "", "uncommitted": 2, "message": "Fix",
             "files": [{"path": "a.txt", "change": "added", "added": 3, "removed": 0, "skipped": ""}], "changed_checks": ["Makefile"],
             "checks": [{"command": "make", "state": "timed_out", "output": "…", "seconds": 600}, {"command": "x", "state": "waiting", "output": "", "seconds": null}]}
            """);
        Assert.Equal(("Took too long in 600 s", "Not run", true), (review.Checks[0].Status, review.Checks[1].Status, review.ChecksWait));
        Assert.Contains("2 files aren’t committed", review.DiscardMessage);
        var lines = Json.Read<List<AgentDiffLine>>("""[{"kind": "gap", "number": 0, "text": ""}, {"kind": "removed", "number": 4, "text": "x"}]""");
        Assert.Equal(new[] { AgentDiffKind.Gap, AgentDiffKind.Removed }, lines.Select(line => line.Kind));
    }

    [Fact]
    public void TheAgentsPageIsAPlaceOfItsOwn()
    {
        using var temp = new TempStore();
        var (model, project, task) = Desk(temp);
        model.Destination = Destination.Agents;
        Assert.False(model.Destination.IsHome);
        Assert.Single(model.Tasks);
        Assert.Equal(project.Id, model.SpaceId);
        model.OpenRuns(task);
        Assert.Equal((project.Id, task.Id, true), (model.Destination.ProjectId, model.SelectedTaskId, model.IsAskedForRuns));
    }

    [Fact]
    public void SettingsAndCommandsAreFound()
    {
        using var temp = new TempStore();
        var (model, _, task) = Desk(temp);
        Assert.Contains(SettingEntry.Matching("codex", model.Connectors.All), entry => entry.Id == "defaultAgent");
        Assert.Contains(PaletteCommands(model), command => command == "agents");
        Assert.DoesNotContain("start-agent", PaletteCommands(model));
        model.SelectedTaskId = task.Id;
        Assert.Contains("start-agent", PaletteCommands(model));
        Assert.DoesNotContain("review-agent", PaletteCommands(model));
    }

    private static List<string> PaletteCommands(AppModel model) => PaletteCommand.Available(model).Select(command => command.Id).ToList();
}
