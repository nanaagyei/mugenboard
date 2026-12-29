using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class DependencyTests
{
    [Fact]
    public void DependencyCanvasMovesAndResets()
    {
        using var temp = new TempStore();
        var store = temp.Store;
        var project = store.CreateProject("Web");
        var lane = store.Lanes(project.Id).First(l => l.Status == TaskStatus.Todo);
        store.CreateTask(lane.Id, "Water", false);
        CanvasFrame Send(string op) => store.Dependencies(project.Id, op, 0, 0, 900, 600);
        var first = Assert.Single(Send("load").Boxes);
        Assert.Equal(first.X + 20, Assert.Single(Send("move-right").Boxes).X);
        Assert.Equal(first.X, Assert.Single(Send("tidy").Boxes).X);
        Assert.Contains("Water", Send("copy").Text);
    }
}
