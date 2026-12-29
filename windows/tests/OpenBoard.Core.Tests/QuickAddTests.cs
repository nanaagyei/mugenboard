using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class QuickAddTests
{
    private static List<string> Chips(QuickAdd quick) => quick.Draft!.Pieces.Where(piece => piece.IsChip).Select(quick.Word).ToList();

    private static void Keep(QuickAdd quick, string word) => quick.Keep(quick.Draft!.Pieces.Single(piece => piece.IsChip && quick.Word(piece) == word));

    [Fact]
    public void AChipAfterAnEmojiTurnsBackIntoText()
    {
        using var temp = new TempStore(seeded: true);
        var quick = new QuickAdd(temp.Model());
        quick.Read("🧑‍💻 Café #WEB !high tomorrow *Bug *foo");
        Assert.Equal(new[] { "#WEB", "!high", "tomorrow", "*Bug" }, Chips(quick));
        Assert.Contains(quick.Draft!.Pieces, piece => piece.Label == "Due Tomorrow");
        Assert.Equal("Enter adds to WEB · To Do", quick.Hint);
        Assert.Equal("Unrecognized, kept in title: *foo", quick.Unrecognized);

        Keep(quick, "tomorrow");
        Keep(quick, "!high");
        Assert.Equal(new[] { "#WEB", "*Bug" }, Chips(quick));
        Assert.Equal("🧑‍💻 Café !high tomorrow *foo", quick.Draft!.Title);

        // Typing on keeps them; changing a word, or what is before it, reads it again.
        quick.Read(quick.Line + " é");
        Assert.Equal(new[] { "#WEB", "*Bug" }, Chips(quick));
        quick.Read(quick.Line.Replace("tomorrow", "today"));
        Assert.Equal(new[] { "#WEB", "today", "*Bug" }, Chips(quick));
        quick.Read("A " + quick.Line);
        Assert.Contains("!high", Chips(quick));
    }

    [Fact]
    public void HalfAnEmojiAndAnEmptyLineAreRead()
    {
        using var temp = new TempStore(seeded: true);
        var quick = new QuickAdd(temp.Model());
        quick.Read("Fix \ud83e today #WEB");
        Assert.Equal(new[] { "today", "#WEB" }, Chips(quick));
        Keep(quick, "today");
        Assert.Equal(new[] { "#WEB" }, Chips(quick));
        quick.Read("");
        Assert.Null(quick.Unrecognized);
        Assert.StartsWith("Choose a project with #KEY (", quick.Hint);
    }

    [Fact]
    public void AddingSavesWhatIsShownAndShowsItOnTheBoard()
    {
        using var temp = new TempStore(seeded: true);
        var settings = AppSettings.InMemory();
        settings.Set(SettingKey.NewTaskPosition, NewTaskPosition.Top);
        var model = temp.Model(settings);
        var web = model.Projects.Single(project => project.Key == "WEB");
        model.Destination = Destination.Project(web.Id);
        var quick = new QuickAdd(model);
        quick.Read("Fix it #WEB !high tomorrow");
        Keep(quick, "tomorrow");
        Assert.True(quick.Add());

        var task = model.Tasks.Single(item => item.Title == "Fix it tomorrow");
        Assert.Equal((Priority.High, null, TaskStatus.Todo), (task.Priority, task.DueDate, task.Status));
        Assert.Equal(model.Tasks.Where(item => item.LaneId == task.LaneId).Min(item => item.SortOrder), task.SortOrder);
        Assert.All(model.Store.TaskHistory(task.Id), change => Assert.Equal("", change.Actor));
    }

    [Fact]
    public void WhatCannotBeSavedSaysWhyAndStays()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        var quick = new QuickAdd(model);
        quick.Read("Fix it");
        Assert.Equal("Create a project first.", quick.Hint);
        Assert.False(quick.Add());
        model.Store.CreateProject("Website");
        quick.Read("tomorrow");
        Assert.False(quick.Add());
        Assert.NotNull(quick.Problem);
        Assert.Equal(quick.Problem, quick.Hint);
        Assert.Equal("tomorrow", quick.Line);
        // Nothing shows in the main window.
        Assert.Null(model.ErrorMessage);
    }

    [Fact]
    public void ItIsFoundAndTheShortcutIsOffAtFirst()
    {
        using var temp = new TempStore(seeded: true);
        var model = temp.Model();
        var asked = 0;
        model.QuickAddAsked += () => asked++;
        PaletteCommand.Matching(model, "quick add").Single(command => command.Id == "quick-add").Run(model);
        Assert.Equal(1, asked);
        Assert.Contains(SettingEntry.Matching("hotkey", model.Connectors.All), entry => entry.Id == SettingKey.QuickAddShortcut);
        Assert.Equal(QuickAddShortcut.Off, model.Settings.Choice(SettingKey.QuickAddShortcut, QuickAddShortcut.CtrlAltT));
        model.Settings.Set(SettingKey.QuickAddShortcut, QuickAddShortcut.CtrlAltT);
        Assert.Equal(QuickAddShortcut.CtrlAltT, model.Settings.Choice(SettingKey.QuickAddShortcut, QuickAddShortcut.Off));
    }
}
