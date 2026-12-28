using OpenBoard.Core;
using Xunit;
using TaskStatus = OpenBoard.Core.TaskStatus;

namespace OpenBoard.Core.Tests;

public class ReminderTests
{
    [Fact]
    public void AReminderIsSetFinishedAndPutOff()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        var project = temp.Store.CreateProject("Launch");
        model.Destination = Destination.Project(project.Id);
        var task = temp.Store.CreateTask(model.Lanes[1].Id, "Call the printer", false);
        task = temp.Store.UpdateTask(task with { DueDate = Day.DaysFromToday(-1) });
        model.Reload();

        Assert.Equal((false, 540), (model.ReminderSettings.IsOn, model.ReminderSettings.Minute));
        model.SetReminderSettings(new() { IsOn = true, Minute = 480 });
        Assert.Equal(new ReminderSettings { IsOn = true, Minute = 480 }, model.ReminderSettings);

        Assert.Null(model.ReminderOf(task.Id));
        model.SetReminder(task.Id, new() { DaysBefore = 1, Minute = 1080 });
        Assert.Equal(new TaskReminder { TaskId = task.Id, DaysBefore = 1, Minute = 1080 }, model.ReminderOf(task.Id));
        model.SetReminder(task.Id, null);
        Assert.Null(model.ReminderOf(task.Id));
        Assert.Null(model.ErrorMessage);

        model.OpenReminder("");
        Assert.Equal(Destination.Home, model.Destination);
        model.OpenReminder(task.Id);
        Assert.Equal(task.Id, model.SelectedTaskId);
        model.Postpone(task.Id);
        Assert.Equal(Day.DaysFromToday(1), model.TasksFor(project.Id).Single().DueDate);
        model.FinishReminded(task.Id);
        Assert.Equal(TaskStatus.Done, model.TasksFor(project.Id).Single().Status);
        // A notification of an item that is gone does nothing.
        model.FinishReminded("gone");
        model.Postpone("gone");
        Assert.Null(model.ErrorMessage);
    }
}
