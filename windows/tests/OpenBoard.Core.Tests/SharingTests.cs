using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class PeopleTests
{
    [Fact]
    public void TheGuideCountsItsSteps()
    {
        using var temp = new TempStore();
        var guide = temp.Model().Sharing.Guide;
        Assert.NotEmpty(guide.About);
        Assert.NotEmpty(guide.Notes);
        var next = 1;
        foreach (var part in guide.Parts)
        {
            Assert.Equal(next, part.First);
            Assert.NotEmpty(part.Steps);
            next += part.Steps.Count;
        }
        Assert.Equal(16, next);
    }

    /// What the People window asks before anything is shared.
    [Fact]
    public void APrivateProjectHasNoSharing()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        var id = temp.Store.CreateProject("Home").Id;
        model.Reload();
        Assert.Null(model.Sharing.Of(id));
        Assert.Null(model.Sharing.People(id));
        Assert.Empty(model.Sharing.Requests(id));
        Assert.False(model.CanInvite(model.Projects.First(project => project.Id == id)));
    }

    [Fact]
    public void AnItemIsAssignedAndEditsLeaveItSo()
    {
        using var temp = new TempStore();
        var project = temp.Store.CreateProject("Website");
        var model = temp.Model();
        model.Destination = Destination.Project(project.Id);
        temp.Store.CreateTask(model.Lanes[1].Id, "Write", false);
        model.Reload();
        Assert.False(model.ShowsPeople(project.Id));

        // The name comes first; the item waits for it.
        model.AssignToMe(model.Tasks.Single());
        Assert.Equal(Presentation.AskName, model.OpenPresentation);
        Assert.Equal("Enter your name first.", model.ProblemSavingName("  "));
        Assert.Null(model.ProblemSavingName(" Ama Mensah "));
        model.AssignToMe(model.TaskWaitingForName!);
        var task = model.Tasks.Single();
        Assert.True(model.IsMine(task));
        Assert.Equal(("Ama Mensah", "AM"), (model.AssigneeOf(task)!.Name, model.AssigneeOf(task)!.Initials));
        Assert.True(model.ShowsPeople(project.Id));

        // Saving the whole item must not lose who has it.
        temp.Store.UpdateTask(task with { Title = "Write it" });
        model.Reload();
        Assert.True(model.IsMine(model.Tasks.Single()));

        Assert.Null(model.ProblemAddingPerson(project.Id, "Ben"));
        Assert.NotNull(model.ProblemAddingPerson(project.Id, " "));
        var ben = model.PeopleIn(project.Id).Single(member => !member.IsMe);
        model.Assign(model.Tasks.Single(), ben.Id);
        Assert.Equal("Ben", model.AssigneeOf(model.Tasks.Single())?.Name);
        model.PersonFilter = new() { ben.Id };
        Assert.True(model.HasActiveFilters && model.MatchesFilters(model.Tasks.Single()));
        model.PersonFilter = new() { "" };
        Assert.False(model.MatchesFilters(model.Tasks.Single()));
        model.ClearFilters();
        Assert.Contains(model.History(model.Tasks.Single()), change => change is { Field: "assignee", Who: "Ama Mensah" });
        model.RemovePerson(ben);
        Assert.Null(model.Tasks.Single().AssigneeId);
        Assert.DoesNotContain(model.PeopleIn(project.Id), member => member.Name == "Ben");
        model.ReturnPerson(ben);
        Assert.Equal(2, model.PeopleIn(project.Id).Count);
    }

    [Fact]
    public void TheFormAssignsAndANewItemGoesToTheOnePersonShown()
    {
        using var temp = new TempStore();
        var project = temp.Store.CreateProject("Website");
        var model = temp.Model();
        model.Destination = Destination.Project(project.Id);
        var todo = model.Lanes.First(lane => lane.Status == TaskStatus.Todo);
        Assert.Null(model.ProblemSavingName("Ama"));
        Assert.Null(model.ProblemAddingPerson(project.Id, "Ben"));
        var ben = model.PeopleIn(project.Id).Single(member => member.Name == "Ben");
        TaskItem Item(string title) => model.Tasks.Single(task => task.Title == title);

        model.BeginNewTask(todo);
        var draft = model.TaskDraft!;
        Assert.Null(draft.AssigneeId);
        Assert.True(model.Create(draft with { Title = "Nobody's" }));
        Assert.True(model.Create(draft with { Title = "Ben's", AssigneeId = ben.Id }));
        Assert.Null(Item("Nobody's").AssigneeId);
        Assert.Equal(ben.Id, Item("Ben's").AssigneeId);

        // Saving the form changes who has it only when the form did.
        var untouched = TaskDraft.Editing(Item("Nobody's"));
        model.AssignToMe(Item("Nobody's"));
        Assert.True(model.Apply(untouched with { Notes = "More" }));
        Assert.True(model.IsMine(Item("Nobody's")));
        Assert.True(model.Apply(TaskDraft.Editing(Item("Ben's")) with { AssigneeId = null }));
        Assert.Null(Item("Ben's").AssigneeId);

        model.PersonFilter = new() { ben.Id };
        model.BeginNewTask(todo);
        Assert.Equal(ben.Id, model.TaskDraft!.AssigneeId);
        Assert.True(model.AddTask("Quick", todo));
        Assert.Equal(ben.Id, Item("Quick").AssigneeId);

        // Nobody, two people, or someone who isn't there: it stays nobody's.
        var me = model.PeopleIn(project.Id).Single(member => member.IsMe);
        foreach (var shown in new HashSet<string>[] { new() { "" }, new() { ben.Id, me.Id }, new() { "gone" } })
        {
            model.PersonFilter = shown;
            model.BeginNewTask(todo);
            Assert.Null(model.TaskDraft!.AssigneeId);
        }
    }

    [Fact]
    public void MyTasksAreMineAndOpenInEveryProject()
    {
        using var temp = new TempStore();
        var web = temp.Store.CreateProject("Website");
        var home = temp.Store.CreateProject("Home");
        var model = temp.Model();
        Assert.Null(model.ProblemSavingName("Ama"));
        foreach (var project in new[] { web, home })
        {
            var todo = model.LanesFor(project.Id).First(lane => lane.Status == TaskStatus.Todo);
            temp.Store.CreateTask(todo.Id, $"{project.Name} mine", false);
            temp.Store.CreateTask(todo.Id, $"{project.Name} other", false);
        }
        model.Reload();
        Assert.Empty(model.MyTasks());
        foreach (var task in model.Tasks.Where(task => task.Title.EndsWith("mine")).ToList()) model.AssignToMe(task);
        Assert.Equal(new[] { "Home mine", "Website mine" }, model.MyTasks().Select(task => task.Title).Order());

        var done = model.LanesFor(web.Id).First(lane => lane.Status == TaskStatus.Done);
        temp.Store.MoveTask(model.Tasks.Single(task => task.Title == "Website mine").Id, done.Id, 0);
        model.Reload();
        Assert.Equal("Home mine", model.MyTasks().Single().Title);
    }

    [Theory]
    [InlineData("Ama Mensah", "AM"), InlineData("ama", "A"), InlineData("Ama van der Berg", "AB"), InlineData("", ""), InlineData("élan 🌍", "É🌍")]
    public void InitialsStandForSomeone(string name, string initials) => Assert.Equal(initials, Member.InitialsOf(name));
}

/// Two boards on one computer, sharing through a local repository. The keys stay in files beside the
/// stores: `OPENBOARD_SECRETS=file`, set below before a store opens.
public class SharingTests
{
    static SharingTests() => Environment.SetEnvironmentVariable("OPENBOARD_SECRETS", "file");

    private static string Repository(TempStore temp)
    {
        var path = Path.Combine(temp.Folder, "remote.git");
        using var git = System.Diagnostics.Process.Start("git", new[] { "init", "--quiet", "--bare", path });
        git.WaitForExit();
        Assert.Equal(0, git.ExitCode);
        return path;
    }

    private static AppModel Person(TempStore temp, string name)
    {
        var model = temp.Model();
        Assert.Null(model.ProblemSavingName(name));
        return model;
    }

    [Fact]
    public async Task TwoPeopleShareAProjectAndSettleAClash()
    {
        using TempStore here = new(), there = new();
        AppModel ama = Person(here, "Ama"), ben = Person(there, "Ben");
        var address = Repository(here);
        var project = here.Store.CreateProject("Launch");
        ama.Destination = Destination.Project(project.Id);
        here.Store.CreateTask(ama.Lanes[1].Id, "First", false);
        ama.Reload();

        ama.ShowSharing(project);
        Assert.IsType<SharingSheet.Share>(ama.SharingSheet);
        await Assert.ThrowsAsync<CoreException>(() => ama.Sharing.Check(address + "-gone"));
        await ama.Sharing.Check(address);
        await ama.Sharing.Share(project.Id, address);
        ama.Reload();
        Assert.True(ama.CanInvite(project));
        // Shared now, so the same command shows who is in.
        ama.ShowSharing(project);
        Assert.IsType<SharingSheet.People>(ama.SharingSheet);

        var link = await ama.Sharing.Invite(project.Id, forMe: false);
        Assert.Single(ama.Sharing.People(project.Id)!.Invitations);
        // A link only shows what it is for.
        Assert.False(ben.OpenLink("https://example.com"));
        Assert.True(ben.OpenLink(link));
        Assert.Equal(new SharingSheet.Join(link), ben.SharingSheet);
        Assert.Empty(ben.Sharing.Projects);
        var read = ben.Sharing.ReadLink(link);
        Assert.Equal(("Launch", "Ama"), (read.Project, read.From));

        var code = await ben.Sharing.Join(link);
        ben.Reload();
        var joining = Assert.Single(ben.Sharing.Joining);
        Assert.Equal((SharingState.Joining, code, "Launch"), (joining.State, joining.Code, joining.DisplayName));

        var request = Assert.Single(await ama.Sharing.Look(project.Id));
        Assert.Equal((code, "Ben", true), (request.Code, request.Name, request.CanLetIn));
        ama.Sharing.Poll();
        Assert.Equal("1 asks to join", ama.Sharing.Of(project.Id)!.Words);
        Assert.Null(await ama.TellOthers(project.Id, "Letting Ben in…", () => ama.Sharing.LetIn(project.Id, code, null)));
        await ben.Sharing.Sync(joining.Number);
        ben.Reload();
        ben.Destination = Destination.Project(project.Id);
        Assert.Equal("First", Assert.Single(ben.Tasks).Title);
        Assert.Equal(2, ama.Sharing.People(project.Id)!.People.Count);

        // Both change the title before either hears of the other.
        ben.Store.UpdateTask(ben.Tasks.Single() with { Title = "Ben's" });
        await Task.Delay(10);
        ama.Store.UpdateTask(ama.Tasks.Single() with { Title = "Ama's" });
        await ama.SyncShared(project);
        await ben.SyncShared(project);
        await ama.SyncShared(project);
        ben.Reload();
        var clash = Assert.Single(ben.ClashesOf(ben.Tasks.Single()));
        Assert.Equal(("title", "Ama", "Ben's", "Ama's", false), (clash.Field, clash.Who, clash.Mine, clash.Theirs, clash.MineCounts));
        ben.Settle(clash, ben.Tasks.Single(), swap: true);
        Assert.Equal("Ben's", ben.Tasks.Single().Title);
        Assert.Empty(ben.ClashesOf(ben.Tasks.Single()));

        // The only owner can't go; Ben can.
        Assert.Null(LeaveQuestion.Of("Launch", ama.Sharing.People(project.Id)!, isOut: false).Keep);
        ben.RequestDelete(project);
        Assert.IsType<SharingSheet.Leave>(ben.SharingSheet);
        Assert.Null(ben.ProjectPendingDeletion);
        Assert.Null(await ben.TellOthers(project.Id, "Leaving…", () => ben.Sharing.Leave(project.Id, delete: true, onlyHere: false)));
        Assert.Empty(ben.Projects);
        Assert.Empty(ben.Sharing.Projects);
    }

    [Fact]
    public async Task AMentionReachesTheInboxAndIsToldOnce()
    {
        using TempStore here = new(), there = new();
        AppModel ama = Person(here, "Ama"), ben = Person(there, "Ben");
        var project = here.Store.CreateProject("Launch");
        ama.Destination = Destination.Project(project.Id);
        var first = here.Store.CreateTask(ama.Lanes[1].Id, "First", false);
        ama.Reload();
        Assert.False(ama.HasInbox);
        ama.ShowInbox();
        Assert.False(ama.Destination.IsInbox);
        await ama.Sharing.Share(project.Id, Repository(here));
        var code = await ben.Sharing.Join(await ama.Sharing.Invite(project.Id, forMe: false));
        ben.Reload();
        await ama.Sharing.Look(project.Id);
        await ama.Sharing.LetIn(project.Id, code, null);
        await ben.Sharing.Sync(ben.Sharing.Joining.Single().Number);
        ben.Reload();
        await ama.SyncShared(project);

        var typing = ama.MentionChoices(project.Id, "Look at **this**, @b");
        Assert.Equal(("@b", "Ben"), (typing.Typed, Assert.Single(typing.People).Name));
        Assert.True(ama.SendComment(first.Id, null, "Look at **this**, @Ben"));
        var comment = Assert.Single(ama.Comments(first.Id));
        Assert.Equal(("Ama", "Look at **this**, @Ben", "@Ben", true), (comment.Who, comment.Text, Assert.Single(comment.Mentions), comment.IsMine));
        Assert.Empty(ama.Inbox.Entries);

        // Ben is elsewhere, with the item open.
        var told = new List<InboxNotice>();
        ben.Told += told.Add;
        ben.Destination = Destination.Project(project.Id);
        ben.SelectedTaskId = first.Id;
        ben.IsInFront = false;
        await ama.SyncShared(project);
        await ben.SyncShared(project);
        ben.Reload();
        var entry = Assert.Single(ben.Inbox.Entries);
        Assert.Equal((InboxReason.Mention, "Ama mentioned you", "Look at this, @Ben", true), (entry.Reason, entry.Line, entry.Short, entry.Unread));
        Assert.Equal(new InboxNotice("Ama mentioned you", $"{entry.About}\nLook at this, @Ben", first.Id), Assert.Single(told));
        Assert.Equal(1, ben.Inbox.Unread);
        ben.IsInFront = true;
        Assert.Equal(0, ben.Inbox.Unread);

        ben.Destination = Destination.Home;
        ben.ShowInbox();
        Assert.True(ben.Destination.IsInbox);
        Assert.False(ben.Destination.IsHome);
        ben.OpenNotice(first.Id);
        Assert.Equal((project.Id, first.Id, true), (ben.Destination.ProjectId, ben.SelectedTaskId, ben.IsAskedForComments));
        ben.OpenNotice("");
        Assert.True(ben.Destination.IsInbox);

        // Only its author changes a comment.
        Assert.False(ben.SendComment(first.Id, comment.Id, "Mine"));
        ben.ErrorMessage = null;
        Assert.True(ama.SendComment(first.Id, comment.Id, "Never mind"));
        Assert.NotNull(ama.Comments(first.Id).Single().EditedAt);
        ama.DeleteComment(comment);
        Assert.Empty(ama.Comments(first.Id));
    }

    [Fact]
    public void ManyAtOnceAreToldAsANumber()
    {
        var entries = Enumerable.Range(0, 4).Select(index => new InboxEntry { Who = index % 2 == 0 ? "Kofi" : "Ben", What = "answered" }).ToList();
        Assert.Equal(new InboxNotice("4 new in your Inbox", "From Ben, Kofi", ""), Assert.Single(InboxNotice.For(entries)));
        Assert.Equal(3, InboxNotice.For(entries.Take(3).ToList()).Count);
    }

    [Fact]
    public async Task WhatOthersChangedIsNewsUntilItIsLookedAt()
    {
        using TempStore here = new(), there = new();
        AppModel ama = Person(here, "Ama"), ben = Person(there, "Ben");
        var project = here.Store.CreateProject("Launch");
        ama.Destination = Destination.Project(project.Id);
        here.Store.CreateTask(ama.Lanes[1].Id, "First", false);
        ama.Reload();
        Assert.False(ama.HasActivity(project.Id));
        ama.ShowActivity(project);
        Assert.Equal(ProjectTab.WorkItems, ama.ProjectTab);

        await ama.Sharing.Share(project.Id, Repository(here));
        var code = await ben.Sharing.Join(await ama.Sharing.Invite(project.Id, forMe: false));
        ben.Reload();
        await ama.Sharing.Look(project.Id);
        await ama.Sharing.LetIn(project.Id, code, null);
        await ben.Sharing.Sync(ben.Sharing.Joining.Single().Number);
        ben.Reload();
        ama.Reload();
        ben.Destination = Destination.Project(project.Id);
        Assert.True(ben.HasActivity(project.Id));
        Assert.Empty(ben.News.Entries);

        var first = ama.Tasks.Single();
        ama.Store.UpdateTask(first with { Priority = Priority.High });
        ama.Store.CreateTask(ama.Lanes[1].Id, "Second", false);
        await ama.SyncShared(project);
        await ben.SyncShared(project);
        Assert.Equal("Ama added 1 task and changed 1.", ben.News.Summary);
        Assert.Equal("Ama set the priority to high", Assert.Single(ben.NewsOn(first.Id)).Line);
        Assert.Empty(ama.News.Entries);

        // Opening an item is looking at it, and marking as read is looking at the rest.
        ben.Open(ben.NewsOn(first.Id).Single());
        Assert.Equal(first.Id, ben.SelectedTaskId);
        Assert.Equal("Ama added 1 task.", ben.News.Summary);
        ben.MarkNewsRead();
        Assert.Empty(ben.News.Entries);

        ben.ShowActivity(project);
        Assert.Equal(ProjectTab.Activity, ben.ProjectTab);
        var today = Assert.Single(ben.Activity.Days(DateTime.Now));
        Assert.Equal("Today", today.Title);
        Assert.Null(ben.Activity.Before);
        ben.ActivityPerson = ben.PeopleIn(project.Id).Single(member => member.IsMe).Id;
        Assert.Empty(ben.Activity.Entries);
        ben.ActivityPerson = null;
        Assert.Equal(today.Entries, ben.Activity.Entries);
        // Another place starts on its board.
        ben.Destination = Destination.Home;
        Assert.Equal(ProjectTab.WorkItems, ben.ProjectTab);
        Assert.Equal("Yesterday", Activity.DayTitle(new DateTime(2027, 2, 28), new DateTime(2027, 3, 1)));
    }

    [Fact]
    public async Task ALinkGoesToTheOpenWindowAndWaitsForItsDialog()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        Assert.False(await LinkDoor.Send(model.StorePath, "mugen://join#1"));
        var opened = System.Threading.Channels.Channel.CreateUnbounded<string>();
        using (new LinkDoor(model.StorePath, link => opened.Writer.TryWrite(link)))
        {
            Assert.False(await LinkDoor.Send(model.StorePath, "https://example.com"));
            Assert.False(await LinkDoor.Send(model.StorePath + "2", "mugen://join#1"));
            foreach (var link in new[] { "mugen://join#1", "MUGEN://join#é", LinkDoor.Show })
            {
                Assert.True(await LinkDoor.Send(model.StorePath, link));
                Assert.Equal(link, await opened.Reader.ReadAsync());
            }
            // One that calls and says nothing doesn't keep the next one out.
            await using var silent = new System.IO.Pipes.NamedPipeClientStream(".", LinkDoor.Name(model.StorePath),
                System.IO.Pipes.PipeDirection.InOut, System.IO.Pipes.PipeOptions.Asynchronous | System.IO.Pipes.PipeOptions.CurrentUserOnly);
            await silent.ConnectAsync(5000);
            Assert.True(await LinkDoor.Send(model.StorePath, "mugen://join#2"));
            Assert.Equal("mugen://join#2", await opened.Reader.ReadAsync());
        }

        var project = temp.Store.CreateProject("Launch");
        model.Reload();
        model.Destination = Destination.Project(project.Id);
        model.BeginNewTask();
        Assert.True(model.OpenLink("mugen://join#1"));
        Assert.Equal(Presentation.NewTask, model.OpenPresentation);
        model.TaskDraft = null;
        model.OfferLink();
        Assert.Equal(new SharingSheet.Join("mugen://join#1"), model.SharingSheet);
        model.SharingSheet = null;
        model.OfferLink();
        Assert.Null(model.SharingSheet);
    }

    [Fact]
    public async Task AskingWhetherMugenIsOpenLeavesItsWindowAlone()
    {
        using var temp = new TempStore();
        var path = temp.Model().StorePath;
        Assert.False(await LinkDoor.Send(path, LinkDoor.IsThere));
        var opened = new System.Collections.Concurrent.ConcurrentQueue<string>();
        using (new LinkDoor(path, opened.Enqueue))
        {
            Assert.True(await LinkDoor.Send(path, LinkDoor.IsThere));
            // The window hears a word before its caller gets the answer.
            Assert.True(await LinkDoor.Send(path, LinkDoor.Show));
            Assert.Equal(new[] { LinkDoor.Show }, opened);
        }
    }

    [Fact]
    public void WordsAndQuestionsFitWhoIsThere()
    {
        var shared = new SharedProject { State = SharingState.Waiting, Waiting = 3 };
        Assert.Equal(new[] { "3 changes waiting", "1 change waiting", "", "Offline", "2 ask to join" }, new[]
        {
            shared, shared with { Waiting = 1 }, shared with { Waiting = 0 }, shared with { State = SharingState.Offline }, shared with { Asking = 2 },
        }.Select(one => one.Words));
        SharingPerson me = new() { Id = "a", IsMe = true, IsOwner = true, Computers = 2 }, other = new() { Id = "b", Computers = 1 };
        Assert.Equal(("Owner, 2 computers", "Joined"), (me.Standing, other.Standing));
        LeaveQuestion Asked(bool isOut, params SharingPerson[] people) => LeaveQuestion.Of("Launch", new() { People = people.ToList() }, isOut);
        Assert.Equal(("Stop Sharing", null), (Asked(false, me).Keep, Asked(false, me).Remove));
        Assert.Equal("You Are the Only Owner", Asked(false, me, other).Title);
        Assert.Equal("Leave and Remove", Asked(false, me, other with { IsOwner = true }).Remove);
        Assert.True(Asked(true, me, other).OnlyHere);
        Assert.Throws<CoreException>(() => { using var temp = new TempStore(); temp.Model().Sharing.ReadLink("mugen://nothing"); });
        Assert.Contains("repository", Asked(false, me).Detail);
        Assert.EndsWith("removed from the relay.", LeaveQuestion.Of("Launch", new() { People = new() { me } }, isOut: false, isOnRelay: true).Detail);
    }

    [Fact]
    public async Task ARelayIsAskedOnlyInPrivate()
    {
        using TempStore here = new();
        var ama = Person(here, "Ama");
        var project = here.Store.CreateProject("Launch");
        var error = await Assert.ThrowsAsync<CoreException>(() => ama.Sharing.CheckRelay("http://relay.example.invalid", "a password"));
        Assert.Contains("https://", error.UserMessage);
        await Assert.ThrowsAsync<CoreException>(() => ama.Sharing.ShareRelay(project.Id, "http://relay.example.invalid", "a password"));
        Assert.False(ama.Sharing.IsOnRelay(project.Id));
        Assert.Null(ama.Sharing.Of(project.Id));
    }
}
