using OpenBoard.Core;
using Xunit;
using TaskStatus = OpenBoard.Core.TaskStatus;

namespace OpenBoard.Core.Tests;

public class TrayTests
{
    private static TaskItem Add(TempStore temp, Lane lane, string title, int? due, Priority priority = Priority.None)
    {
        var task = temp.Store.CreateTask(lane.Id, title, false);
        return temp.Store.UpdateTask(task with { DueDate = due is { } days ? Day.DaysFromToday(days) : null, Priority = priority });
    }

    [Fact]
    public void TheMenuHasWhatIsLateAndDueTodayInEveryProject()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        var web = temp.Store.CreateProject("Web");
        var app = temp.Store.CreateProject("App");
        var webLane = temp.Store.Lanes(web.Id).First(lane => lane.Status == TaskStatus.Todo);
        var appLane = temp.Store.Lanes(app.Id).First(lane => lane.Status == TaskStatus.Todo);
        Add(temp, webLane, "Low today", 0, Priority.Low);
        Add(temp, appLane, "Urgent today", 0, Priority.Urgent);
        Add(temp, webLane, "Yesterday", -1);
        Add(temp, appLane, "Last week", -7);
        Add(temp, webLane, "Tomorrow", 1);
        Add(temp, webLane, "Some day", null);
        var done = Add(temp, webLane, "Finished", 0);
        temp.Store.SetTaskStatus(done.Id, TaskStatus.Done);
        model.Reload();

        foreach (var page in new[] { Destination.Home, Destination.Project(web.Id) })
        {
            model.Destination = page;
            var menu = TrayMenu.Of(model);
            Assert.Equal(new[] { "Last week", "Yesterday" }, menu.Late.Select(Title));
            Assert.Equal(new[] { "Urgent today", "Low today" }, menu.Today.Select(Title));
            Assert.Equal(0, menu.More);
        }

        static string Title(TrayTask task) => task.Text.Split("  ", 2)[1];
    }

    [Fact]
    public void WhatIsAssignedToSomeoneElseStaysOut()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        var project = temp.Store.CreateProject("Web");
        var lane = temp.Store.Lanes(project.Id).First(lane => lane.Status == TaskStatus.Todo);
        var ben = temp.Store.AddMember(project.Id, "Ben");
        temp.Store.SetAssignee(Add(temp, lane, "For Ben", 0).Id, ben.Id);
        Add(temp, lane, "For nobody", 0);
        model.Reload();

        Assert.Equal("For nobody", Assert.Single(TrayMenu.Of(model).Today).Text.Split("  ")[1]);
    }

    [Fact]
    public void ALongListSaysHowManyMoreThereAre()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        var project = temp.Store.CreateProject("Web");
        var lane = temp.Store.Lanes(project.Id).First(lane => lane.Status == TaskStatus.Todo);
        for (var number = 0; number < 7; number++) Add(temp, lane, $"Late {number}", -1);
        for (var number = 0; number < 6; number++) Add(temp, lane, $"Today {number}", 0);
        model.Reload();

        var menu = TrayMenu.Of(model);
        Assert.Equal((7, 3, 3), (menu.Late.Count, menu.Today.Count, menu.More));
    }

    [Fact]
    public void ATitleIsShownAsItWasTyped()
    {
        // In a Windows menu "&" underlines the next letter and a tab starts the shortcut column.
        Assert.Equal("WEB-1  Fish && chips now", TrayMenu.Text("WEB-1", "Fish & chips\tnow"));
        Assert.Equal("WEB-1  One two", TrayMenu.Text("WEB-1", "One\r\ntwo"));
        Assert.Equal("WEB-1  Untitled", TrayMenu.Text("WEB-1", "  "));
    }

    [Fact]
    public void ALongTitleIsNotCutInsideACharacter()
    {
        var family = "👨‍👩‍👧";
        var text = TrayMenu.Text("WEB-1", new string('a', TrayMenu.LongestTitle - 2) + family + "bcd");
        Assert.Equal("WEB-1  " + new string('a', TrayMenu.LongestTitle - 2) + family + "…", text);
        Assert.Equal("WEB-1  " + new string('é', TrayMenu.LongestTitle), TrayMenu.Text("WEB-1", new string('é', TrayMenu.LongestTitle)));
    }

    [Theory]
    [InlineData(true, false, true)]
    [InlineData(true, true, false)]
    [InlineData(false, false, false)]
    [InlineData(false, true, false)]
    public void ClosingKeepsMugenOnlyWhileItsIconIsThere(bool iconShown, bool quitting, bool hides) =>
        Assert.Equal(hides, TrayRules.HidesOnClose(iconShown, quitting));

    [Theory]
    [InlineData(false, false, StartAs.Window)]
    [InlineData(false, true, StartAs.Window)]
    [InlineData(true, true, StartAs.Tray)]
    [InlineData(true, false, StartAs.Minimized)]
    public void StartedByWindowsItStaysOutOfTheWay(bool background, bool iconShown, StartAs expected) =>
        Assert.Equal(expected, TrayRules.Start(background, iconShown));

    [Fact]
    public void BothAreOffUntilThePersonTurnsThemOn()
    {
        Assert.False(AppSettings.InMemory().Bool(SettingKey.TrayIcon));
        Assert.Equal(LoginState.Off, new LoginStart(new MemoryLoginEntry(), @"C:\Mugen\Mugen.exe", _ => true).State);
        Assert.Equal(SettingKey.TrayIcon, SettingEntry.Matching("tray").First().Id);
        Assert.Equal(SettingEntry.StartsAtLogin.Id, SettingEntry.Matching("login").First().Id);
    }
}
