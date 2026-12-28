using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class SavedViewTests
{
    [Fact]
    public void ViewsSaveOpenAndDelete()
    {
        using var temp = new TempStore(seeded: true);
        var model = temp.Model();
        var web = model.Projects[0];
        model.Destination = Destination.Project(web.Id);
        Assert.False(model.CanSaveView);
        model.DueFilter = new() { DueWindow.None };
        Assert.All(model.Tasks.Where(model.MatchesFilters), task => Assert.Null(task.DueDate));
        model.DueFilter = new();

        var urgent = model.Tasks.Where(task => task.Priority == Priority.Urgent).Select(task => task.Id).Order().ToList();
        Assert.NotEmpty(urgent);
        model.PriorityFilter = new() { Priority.Urgent };
        Assert.Equal(urgent, model.Tasks.Where(model.MatchesFilters).Select(task => task.Id).Order());

        model.BeginSavingView();
        var draft = model.ViewBeingSaved!;
        Assert.NotNull(draft.Everywhere);
        Assert.True(model.SaveView(draft, "Urgent", isForAll: false));
        Assert.Equal("Urgent", model.OpenView?.Name);
        Assert.False(model.SaveView(draft, "urgent", isForAll: false));
        Assert.NotNull(model.ErrorMessage);
        model.ErrorMessage = null;

        // Leaving clears the filter, and the view brings it back.
        model.Destination = Destination.Home;
        Assert.False(model.HasActiveFilters);
        model.Show(model.ViewsFor(web.Id).Single());
        Assert.Equal(urgent, model.Tasks.Where(model.MatchesFilters).Select(task => task.Id).Order());

        Assert.True(model.SaveView(draft, "Urgent everywhere", isForAll: true));
        var everywhere = model.OpenView!;
        Assert.Equal(Destination.View(everywhere.Id), model.Destination);
        Assert.False(model.Destination.IsHome);
        Assert.All(model.TasksOf(everywhere), task => Assert.Equal(Priority.Urgent, task.Priority));
        model.DeleteView(everywhere);
        Assert.True(model.Destination.IsHome);

        // A label belongs to one project, and a view whose label is gone shows nothing rather than everything.
        model.Destination = Destination.Project(web.Id);
        var label = model.Labels[0];
        model.LabelFilter = new() { label.Id };
        model.BeginSavingView();
        Assert.Null(model.ViewBeingSaved!.Everywhere);
        Assert.True(model.SaveView(model.ViewBeingSaved!, "Labeled", isForAll: true));
        Assert.Equal(web.Id, model.OpenView!.ProjectId);
        temp.Store.DeleteLabel(label.Id);
        model.Reload();
        Assert.True(model.OpenView!.IsPartial);
        Assert.DoesNotContain(model.Tasks, model.MatchesFilters);

        Assert.Equal(1, model.PlaceOf(model.ViewsFor(web.Id)[0], 1));
        model.MoveView(model.ViewsFor(web.Id)[0], 1);
        Assert.Equal(new[] { "Labeled", "Urgent" }, model.ViewsFor(web.Id).Select(view => view.Name));
    }

    [Fact]
    public void BlockedItemsFilter()
    {
        using var temp = new TempStore(seeded: true);
        var model = temp.Model();
        model.Destination = Destination.Project(model.Projects[0].Id);
        model.Filter = new TaskFilter { Blocked = true };
        Assert.Equal(model.Tasks.Where(task => model.IsBlocked(task.Id)).Select(task => task.Id), model.Tasks.Where(model.MatchesFilters).Select(task => task.Id));
    }
}
