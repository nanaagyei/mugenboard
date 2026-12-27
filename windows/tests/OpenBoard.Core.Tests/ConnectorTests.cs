using System.Diagnostics;
using System.Text.Json;
using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

/// Against the real core, with a connector that is a small script.
public class ConnectorTests
{
    private const string Manifest = """
        {"id":"fixture","name":"Fixture","version":"1.0.0","author":"Ama","contract":1,"check":true,
         "homepage":"https://example.com/fixture",
         "run":{"windows":"fixture.cmd","linux":"fixture.cmd","macos":"fixture.cmd"},
         "mode":"schedule","every":"15m","permissions":["read"],
         "settings":[
           {"key":"token","label":"Token","type":"secret"},
           {"key":"limit","label":"Limit","type":"number","max":100},
           {"key":"repo","label":"Repository","type":"choice","options_from":"repos"}],
         "project_settings":[{"key":"source","label":"Source","type":"text","required":true}],
         "actions":[{"id":"slow","label":"Slow"},{"id":"send","label":"Send","hidden":true}]}
        """;

    // `slow` says how far it is and then waits half a minute, for a test that stops it.
    private const string WindowsScript = """
        @echo off
        if "%1"=="check" echo {"ok": true, "message": "Signed in"}
        if "%1"=="options" echo {"options": [{"value": "o/r", "label": "o/r (public)"}, "x/y"]}
        if "%1"=="run" echo {"status": "Imported"}
        if "%1"=="run" echo {"question": {"title": "Send it?", "message": "2 changes", "choices": [{"action": "send", "label": "Send"}]}}
        if "%2"=="slow" echo {"status": "Halfway", "progress": 0.5}
        if "%2"=="slow" ping -n 30 127.0.0.1 >nul
        """;
    private const string UnixScript = """
        #!/bin/sh
        cat >/dev/null
        case "$1 $2" in
          "check "*) echo '{"ok": true, "message": "Signed in"}' ;;
          "options "*) echo '{"options": [{"value": "o/r", "label": "o/r (public)"}, "x/y"]}' ;;
          "run "*) echo '{"status": "Imported"}'
                   echo '{"question": {"title": "Send it?", "message": "2 changes", "choices": [{"action": "send", "label": "Send"}]}}' ;;
          "action slow") echo '{"status": "Halfway", "progress": 0.5}'; exec sleep 30 ;;
        esac
        """;

    private static string Fixture(TempStore temp)
    {
        var folder = Directory.CreateDirectory(Path.Combine(temp.Folder, "fixture")).FullName;
        File.WriteAllText(Path.Combine(folder, "connector.json"), Manifest);
        var program = Path.Combine(folder, "fixture.cmd");
        File.WriteAllText(program, OperatingSystem.IsWindows()
            ? WindowsScript.ReplaceLineEndings("\r\n") : UnixScript.ReplaceLineEndings("\n"));
        if (!OperatingSystem.IsWindows())
            File.SetUnixFileMode(program, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
        return folder;
    }

    private static ConnectorsModel Added(TempStore temp, List<string> errors)
    {
        var connectors = new ConnectorsModel(temp.Store, errors.Add);
        var folder = Fixture(temp);
        Assert.NotNull(connectors.Add(folder, connectors.Inspect(folder)!));
        return connectors;
    }

    private static async Task Until(ConnectorsModel connectors, Func<bool> done)
    {
        var clock = Stopwatch.StartNew();
        while (!done())
        {
            Assert.True(clock.Elapsed < TimeSpan.FromSeconds(20), "it never came");
            await Task.Delay(50);
            connectors.Poll();
        }
    }

    [Fact]
    public void AddsAfterLookingAndSavesEachSettingAtOnce()
    {
        using var temp = new TempStore();
        var errors = new List<string>();
        var connectors = new ConnectorsModel(temp.Store, errors.Add);
        var changes = 0;
        connectors.Changed += () => changes++;
        var folder = Fixture(temp);
        var proposal = connectors.Inspect(folder)!;
        Assert.Equal(("Fixture", "Version 1.0.0 by Ama"), (proposal.Name, proposal.Byline));
        Assert.True(proposal.Permissions.Single().IsNew);

        // It asks for more than it showed: not added.
        File.WriteAllText(Path.Combine(folder, "connector.json"), Manifest.Replace("[\"read\"]", "[\"read\",\"delete\"]"));
        Assert.Null(connectors.Add(folder, proposal));
        Assert.Contains("changed since you looked", errors.Single());
        Assert.Empty(connectors.All);
        errors.Clear();

        Assert.NotNull(connectors.Add(folder, connectors.Inspect(folder)!));
        var added = connectors.All.Single();
        Assert.Equal(("Off", false, true), (added.Summary, added.Enabled, added.Check));
        Assert.Equal("slow", added.Actions.Single().Id);
        Assert.Equal("https://example.com/fixture", added.Website?.AbsoluteUri);

        var limit = added.Settings.Single(field => field.Key == "limit");
        Assert.Null(connectors.Set(added.Id, limit.Key, limit.Typed("10")));
        Assert.Equal("10", limit.Shown(connectors.Find(added.Id)!.Value("limit")));
        Assert.Contains("100", connectors.Set(added.Id, limit.Key, limit.Typed("101")));
        Assert.NotNull(connectors.Set(added.Id, limit.Key, limit.Typed("ten")));
        Assert.Null(connectors.Set(added.Id, limit.Key, limit.Typed(" ")));
        Assert.Equal("", limit.Shown(connectors.Find(added.Id)!.Value("limit")));

        Assert.Null(connectors.SetEvery(added.Id, "1h"));
        Assert.Equal("1h", connectors.Find(added.Id)!.Every);
        Assert.NotNull(connectors.SetEvery(added.Id, "1m"));
        Assert.Equal(new[] { "15m", "30m", "1h", "6h", "1d" }, connectors.Find(added.Id)!.Paces().Select(pace => pace.Every));
        Assert.True(changes > 5);
        Assert.Empty(errors);
    }

    [Fact]
    public void RunsOneSchedulerAndKeepsProjectSettingsSeparate()
    {
        using var temp = new TempStore(seeded: true);
        using var other = ProjectStore.Open(temp.Path);
        var errors = new List<string>();
        var connectors = Added(temp, errors);
        var projects = temp.Store.Projects(false);
        connectors.Start();
        try
        {
            Assert.True(connectors.RunsHere);
            Assert.False(other.Hub<bool>("start"));
            Assert.Contains("Source", connectors.SetEnabled("fixture", true, projects[0].Id));
            Assert.Null(connectors.Set("fixture", "source", "\"demo\"", projects[0].Id));
            Assert.Null(connectors.SetEnabled("fixture", true, projects[0].Id));
            Assert.True(connectors.ForProject("fixture", projects[0].Id).Enabled);
            Assert.False(connectors.ForProject("fixture", projects[1].Id).Enabled);
            Assert.Equal(new[] { projects[0].Id }, connectors.All.Single().Projects);
        }
        finally { connectors.Stop(); }
        Assert.Empty(errors);
    }

    [Fact]
    public async Task ARunsQuestionShowsOverTheWindowUntilItIsPutOff()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        var connectors = model.Connectors;
        var folder = Fixture(temp);
        connectors.Add(folder, connectors.Inspect(folder)!);
        connectors.Start();
        try
        {
            connectors.Run("fixture");
            await Until(connectors, () => connectors.Asking is not null);
            Assert.Equal("Imported", connectors.All.Single().LastRun?.Status);
            Assert.True(connectors.NeedsAttention);

            // Never over something that's open already.
            model.IsManagingProjects = true;
            model.OfferConnectorQuestion();
            Assert.Equal(Presentation.ManageProjects, model.OpenPresentation);
            model.IsManagingProjects = false;
            model.OfferConnectorQuestion();
            Assert.Equal(Presentation.ConnectorQuestion, model.OpenPresentation);
            model.IsSearching = true;
            Assert.Null(model.ConnectorAsking);
            model.IsSearching = false;

            connectors.PutOff(connectors.Asking!);
            model.OfferConnectorQuestion();
            Assert.Null(model.OpenPresentation);
            Assert.NotNull(connectors.All.Single().Question);

            await connectors.Choose("fixture", connectors.All.Single().Question!.Choices.Single());
            Assert.Null(connectors.All.Single().Question);
            Assert.Null(connectors.Answer("fixture"));
        }
        finally { connectors.Stop(); }
    }

    [Fact]
    public async Task WhatTakesAWhileNeverBlocksAndCanBeStopped()
    {
        using var temp = new TempStore();
        var errors = new List<string>();
        var connectors = Added(temp, errors);
        await connectors.Check("fixture");
        Assert.Equal((true, "Signed in"), (connectors.Answer("fixture")!.Ok, connectors.Answer("fixture")!.Message));
        var options = await connectors.Options("fixture", "repos");
        Assert.Equal(new[] { ("o/r", "o/r (public)"), ("x/y", "x/y") }, options.Select(option => (option.Value, option.Label)));

        var clock = Stopwatch.StartNew();
        var slow = connectors.RunAction("fixture", "slow");
        Assert.False(slow.IsCompleted);
        Assert.Equal("slow", connectors.WorkingOn("fixture"));
        await Until(connectors, () => connectors.All.Single().LiveStatus == "Halfway");
        Assert.Equal((true, 0.5, "Halfway"), (connectors.All.Single().Running, connectors.All.Single().Progress, connectors.All.Single().Summary));
        // A second click while it works does nothing.
        Assert.True(connectors.Check("fixture").IsCompleted);
        connectors.StopRun("fixture");
        await slow;
        Assert.True(clock.Elapsed < TimeSpan.FromSeconds(15), $"it took {clock.Elapsed}");
        Assert.Null(connectors.WorkingOn("fixture"));
        Assert.Equal((false, "Stopped."), (connectors.Answer("fixture")!.Ok, connectors.Answer("fixture")!.Message));

        var seen = new List<(string, double?)>();
        using var cancel = new CancellationTokenSource();
        var answer = await temp.Store.RunAsync<ConnectorAnswer>("hub_action", new { id = "fixture", action = "slow" },
            (status, progress) =>
            {
                seen.Add((status, progress));
                if (status == "Halfway") cancel.Cancel();
            }, cancel.Token);
        Assert.Equal(("Halfway", 0.5), seen[^1]);
        Assert.Equal("Stopped.", answer.Message);
        var refused = await Assert.ThrowsAsync<CoreException>(() => temp.Store.RunAsync<ConnectorAnswer>("hub_check", new { id = "nobody" }));
        Assert.Equal(CoreErrorKind.InvalidInput, refused.Kind);

        await connectors.Remove("fixture");
        Assert.Empty(connectors.All);
        Assert.Empty(errors);
    }

    [Fact]
    public void ASecretGoesInAndNeverComesOut()
    {
        // In a file beside the store, not this computer's password store. Elsewhere than on Windows a
        // program can't set this for the core inside it, so it has to be set before the tests start.
        if (OperatingSystem.IsWindows()) Environment.SetEnvironmentVariable("OPENBOARD_SECRETS", "file");
        else if (Environment.GetEnvironmentVariable("OPENBOARD_SECRETS") != "file") return;
        using var temp = new TempStore();
        var connectors = Added(temp, new List<string>());
        var token = connectors.All.Single().Settings.Single(field => field.Kind == "secret");
        Assert.Null(connectors.Set("fixture", token.Key, token.Typed("tell-nobody")));
        Assert.True(connectors.All.Single().Value(token.Key)!.SecretSaved);
        foreach (var answer in new[]
        {
            temp.Store.Hub<JsonElement>("list"), temp.Store.Hub<JsonElement>("get", new { id = "fixture" }),
            temp.Store.Hub<JsonElement>("log", new { id = "fixture" }),
        })
            Assert.DoesNotContain("tell-nobody", answer.GetRawText());
        Assert.Null(connectors.Set("fixture", token.Key, null));
        Assert.False(connectors.All.Single().Value(token.Key)!.SecretSaved);
    }

    [Fact]
    public void SearchFindsAConnectorAndItsSettings()
    {
        using var temp = new TempStore();
        var connectors = Added(temp, new List<string>());
        var found = SettingEntry.Matching("repository", connectors.All).Single(entry => entry.Pane == SettingsTab.Connectors);
        Assert.Equal((SettingsTab.Connectors, "Repository", "Connectors › Fixture"), (found.Pane, found.Title, found.Location));
        Assert.Equal("fixture", SettingEntry.ConnectorOf(found.Id));
        Assert.Contains(SettingEntry.Matching("fixture", connectors.All), entry => entry.Id == SettingEntry.ConnectorId("fixture"));
        Assert.Empty(SettingEntry.Matching("fixture"));
        Assert.Null(SettingEntry.ConnectorOf(SettingEntry.AutomaticBackups.Id));
    }

    [Theory]
    [InlineData("javascript:alert(1)")]
    [InlineData("file:///C:/Windows/notepad.exe")]
    [InlineData("notepad.exe")]
    [InlineData("")]
    public void OnlyAWebAddressOpensAsAHomepage(string homepage) => Assert.Null(new ConnectorInfo { Homepage = homepage }.Website);

    [Theory]
    [InlineData("toggle", "true", "true")]
    [InlineData("toggle", "false", "false")]
    [InlineData("number", "10", "10")]
    [InlineData("number", " 2.5 ", "2.5")]
    [InlineData("number", "ten", "\"ten\"")]
    [InlineData("list", "one\r\n\r\n two \r", "[\"one\",\"two\"]")]
    [InlineData("list", "\n", null)]
    [InlineData("mapping", "{\"Open\":\"To Do\"}", "{\"Open\":\"To Do\"}")]
    [InlineData("text", " true ", "\"true\"")]
    [InlineData("text", "  ", null)]
    [InlineData("secret", " kept as typed ", "\" kept as typed \"")]
    [InlineData("secret", "", null)]
    public void FieldsAreSavedAsTheirKindOfJson(string kind, string text, string? json) =>
        Assert.Equal(json, new ConnectorField { Kind = kind }.Typed(text));

    [Fact]
    public void SavedValuesShowAsText()
    {
        static ConnectorValue Saved(object value) => new() { ValueJson = JsonSerializer.Serialize(value) };
        Assert.Equal("one\ntwo", new ConnectorField { Kind = "list" }.Shown(Saved(new[] { "one", "two" })));
        Assert.Equal("true", new ConnectorField { Kind = "toggle" }.Shown(Saved(true)));
        Assert.Equal("auto", new ConnectorField { Kind = "text", DefaultJson = "\"auto\"" }.Shown(null));
        var pairs = new ConnectorField { Kind = "mapping" }.Mapping(Saved(new Dictionary<string, string> { ["b"] = "Done", ["a"] = "To Do" }));
        Assert.Equal(new[] { "a", "b" }, pairs.Keys);
    }
}
