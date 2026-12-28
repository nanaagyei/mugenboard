using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;
using Windows.System;

namespace OpenBoard.App;

/// The people of a project: who is in, how sharing is doing, and who asks to join. Every change saves at
/// once, and it follows what others do while it's open.
internal sealed class PeopleDialog
{
    /// How often to look who asks to join while an invitation is open, more often than it syncs by itself.
    private static readonly TimeSpan LookEvery = TimeSpan.FromSeconds(10);

    private readonly MainWindow shell;
    private readonly AppModel model;
    private readonly Project project;
    private readonly ContentDialog dialog;
    private readonly StackPanel status = new() { Spacing = 10 };
    private readonly StackPanel list = new() { Spacing = 6 };
    private readonly ContentControl body = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
    private readonly TextBlock problem = Ui.Text("", 13, null, Ui.Caution, wrap: true).Id("people-problem");
    private readonly TextBlock note = Ui.Text("", 12, null, Ui.TextSecondary, wrap: true);
    private readonly DispatcherTimer clock = new() { Interval = LookEvery };
    private string drawn = "";
    private bool isLooking;
    private bool isClosed;

    private PeopleDialog(MainWindow shell, Project project)
    {
        this.shell = shell;
        this.project = project;
        model = shell.Model;
        var name = new TextBox { PlaceholderText = "Add someone by name" }.Id("people-new", "Add someone by name");
        void Add()
        {
            if (name.Text.Trim().Length == 0) return;
            Say(model.ProblemAddingPerson(project.Id, name.Text));
            if (problem.Text.Length == 0) name.Text = "";
        }
        var isComposing = Ui.TrackComposition(name);
        name.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            if (!isComposing()) Add();
        };
        body.Content = Ui.Column(14, status, list,
            Ui.Columns("*,auto", name, Ui.Button("Add", Add).Id("people-add").Margin(8, 0, 0, 0)));
        var content = Ui.Column(12, new ScrollViewer { Content = Ui.Column(12, body, note), MaxHeight = 540, Padding = new Thickness(0, 0, 12, 0) }, problem);
        content.Width = 532;
        dialog = new ContentDialog
        {
            Title = $"People in {project.Name}",
            Content = content,
            CloseButtonText = "Done",
            DefaultButton = ContentDialogButton.None,
        }.Id("people-dialog");
        dialog.Resources["ContentDialogMaxWidth"] = 640.0;
        dialog.Resources["ContentDialogMaxHeight"] = 800.0;
        clock.Tick += (_, _) => _ = Look();
        dialog.Opened += (_, _) =>
        {
            model.Reloaded += Fill;
            model.Sharing.Changed += Fill;
            clock.Start();
            _ = Look();
        };
        dialog.Closed += (_, _) =>
        {
            isClosed = true;
            model.Reloaded -= Fill;
            model.Sharing.Changed -= Fill;
            clock.Stop();
        };
        Fill();
    }

    public static ContentDialog Build(MainWindow shell, Project project) => new PeopleDialog(shell, project).dialog;

    private void Say(string? wrong) => problem.Text = wrong ?? "";

    /// Who asks to join. What is in the way is in the project's line.
    private async Task Look()
    {
        if (isLooking || model.Sharing.Working.ContainsKey(project.Id) || model.Sharing.People(project.Id) is not { Invitations.Count: > 0 }) return;
        isLooking = true;
        try { await model.Sharing.Look(project.Id); }
        catch (CoreException error) { Program.Log(error.Message); }
        isLooking = false;
        model.Sharing.Reload();
        Fill();
    }

    private async Task Tell(string said, Func<Task> work)
    {
        Say(null);
        var wrong = await model.TellOthers(project.Id, said, work);
        // Closed meanwhile: a failure still has to be seen.
        if (isClosed && wrong is not null) model.ErrorMessage = wrong;
        else Say(wrong);
    }

    private void Fill()
    {
        if (isClosed) return;
        var shared = model.Sharing.Of(project.Id);
        var people = model.Sharing.People(project.Id);
        var requests = shared is null ? new List<SharingRequest>() : model.Sharing.Requests(project.Id);
        var members = model.People.Where(member => member.ProjectId == project.Id)
            .OrderBy(member => member.State).ThenByDescending(member => member.IsMe).ToList();
        var working = model.Sharing.Working.GetValueOrDefault(project.Id);
        var now = Json.Write(new { shared, people, requests, members, working, model.Profile, Ui.IsDark });
        // Drawn again only when something changed, so the focus stays where it is.
        if (now == drawn) return;
        drawn = now;
        body.IsEnabled = working is null;
        FillStatus(shared, working);
        list.Children.Clear();
        foreach (var request in requests) list.Children.Add(Request(request, people, members));
        if (members.Count == 0) list.Children.Add(Ui.Caption("Only you. Set your name in Settings to show up here."));
        foreach (var member in members) list.Children.Add(Person(member, shared, people?.People.FirstOrDefault(person => person.Id == member.Id)));
        foreach (var invitation in people?.Invitations ?? new()) list.Children.Add(Invitation(invitation, members));
        note.Text = shared is not null
            ? "Whoever joined changes their own name. Someone who is only on the board has a name here and sees nothing."
            : "Their names are for this board only; no one is told or invited. When someone is removed, their name stays in History and their open work items become unassigned.";
    }

    private void FillStatus(SharedProject? shared, string? working)
    {
        status.Children.Clear();
        if (shared is null)
        {
            status.Children.Add(Ui.Columns("*,auto", Ui.Caption("Only on this computer.").Id("people-status"),
                Ui.Button("Share Project…", () => model.SharingSheet = new SharingSheet.Share(project)).Id("people-share")));
            return;
        }
        if (working is not null) status.Children.Add(GitHubParts.Waiting(working));
        else
            status.Children.Add(Ui.Columns("auto,*,auto", SharingParts.Icon(shared, 16).Margin(0, 0, 10, 0),
                Ui.Text(shared.Line, wrap: true).Id("people-status"),
                shared.IsOut ? null : Ui.Button("Sync Now", () => _ = Tell("Syncing…", () => model.Sharing.Sync(shared.Number))).Id("people-sync").Margin(10, 0, 0, 0)));
        // Everyone adds their own computers; other people are an owner's to invite.
        var actions = new FlowPanel { Spacing = 8 };
        if (model.CanInvite(project))
            actions.Children.Add(Ui.Button("Invite Someone…", () => model.SharingSheet = new SharingSheet.Invite(project, ForMe: false), accent: true).Id("people-invite"));
        if (!shared.IsOut)
            actions.Children.Add(Ui.Button("Add My Other Computer…", () => model.SharingSheet = new SharingSheet.Invite(project, ForMe: true)).Id("people-invite-me"));
        actions.Children.Add(Ui.Button(shared.People.Count > 1 ? "Leave…" : "Stop Sharing…", () => model.SharingSheet = new SharingSheet.Leave(project)).Id("people-leave"));
        status.Children.Add(actions);
        status.Children.Add(SharingParts.Warning(model));
    }

    /// Someone who asks to join, above everyone else.
    private Border Request(SharingRequest request, SharingPeople? people, List<Member> members)
    {
        var letIn = !request.CanLetIn ? null
            : Ui.Button("Let In…", () => model.SharingSheet = new SharingSheet.LetIn(project, request), accent: true).Id("people-let-in").Margin(10, 0, 0, 0);
        return Ui.Card(Ui.Columns("auto,*,auto", Ui.Icon("\uE8FA", 16, Ui.AccentText).Margin(0, 0, 10, 0),
            Ui.Text(request.Line, wrap: true).Id("people-request"), letIn), padding: 10, radius: 6);
    }

    private Grid Invitation(SharingInvitation invitation, List<Member> members)
    {
        var whose = members.FirstOrDefault(member => member.Id == invitation.Person) is { } of ? $"Another computer of {of.Name}" : "An open invitation";
        return Ui.Columns("auto,*,auto", Ui.Icon("\uE715", 16, Ui.TextSecondary).Margin(6, 0, 16, 0),
            Ui.Text($"{whose}. {invitation.Ends}", 14, null, Ui.TextSecondary, wrap: true).Id("people-invitation"),
            Ui.Button("Cancel", () => _ = Tell("Canceling the invitation…", () => model.Sharing.CancelInvitation(project.Id, invitation.Id))).Id("people-cancel-invitation"));
    }

    private Grid Person(Member member, SharedProject? shared, SharingPerson? joined)
    {
        var isRemoved = member.State == MemberState.Removed;
        var beside = isRemoved ? "Removed" : shared is null ? "" : joined?.Standing ?? "Only on the board";
        var who = Ui.Row(10, PersonParts.Picture(member, 28), Ui.Text(member.Name).Id($"person-{member.Name}"),
            member.IsMe ? Ui.Caption("You") : null, beside.Length > 0 ? Ui.Caption(beside).Id($"person-standing-{member.Name}") : null);
        if (isRemoved) who.Opacity = 0.6;
        Button? action = null;
        if (isRemoved) action = Ui.Button("Bring Back", () => model.ReturnPerson(member)).Id($"person-return-{member.Name}");
        else if (member.IsMe && model.Profile.Name.Length > 0)
            action = Ui.Button("Change…", () =>
            {
                dialog.Hide();
                shell.OpenSettings(SettingsTab.General, SettingEntry.You.Id);
            }).Id("person-change-me");
        else if (joined is null || shared is { IsOwner: true, IsOut: false })
        {
            var more = Ui.IconButton("\uE712", "Change this person", () => { }, 14).Id($"person-more-{member.Name}");
            more.Flyout = Ui.Menu(joined is null ? OnBoard(member, more) : Joined(member, joined, more));
            action = more;
        }
        return Ui.Columns("*,auto", who, action);
    }

    /// What can be done about someone who is only a name here.
    private MenuFlyoutItemBase?[] OnBoard(Member member, Button at) => new MenuFlyoutItemBase?[]
    {
        Ui.Item("Rename…", () => Later(() => Rename(member, at)), id: "person-rename"),
        model.Profile.Name.Length > 0 ? Ui.Item("This Is Me", () => model.SetThisIsMe(member), id: "person-this-is-me") : null,
        Ui.Item("Remove…", () => Later(() => Dialogs.ConfirmInline(at, $"Remove {member.Name}?",
            "Their open work items become unassigned. Their name stays in History.", "Remove", () => model.RemovePerson(member))), id: "person-remove"),
    };

    /// What an owner can do about someone who joined.
    private MenuFlyoutItemBase?[] Joined(Member member, SharingPerson person, Button at) => new MenuFlyoutItemBase?[]
    {
        Ui.Item(person.IsOwner ? "No Longer an Owner" : "Make an Owner",
            () => _ = Tell("Telling the others…", () => model.Sharing.SetOwner(project.Id, member.Id, !person.IsOwner)), id: "person-owner"),
        Ui.Item("Remove…", () => Later(() => Dialogs.ConfirmInline(at, $"Remove {member.Name}?",
            $"{member.Name} keeps what’s already on their computer, but gets nothing new. Their open work items become unassigned. Take away their access to the repository too.",
            "Remove", () => _ = Tell("Removing them and changing the key…", () => model.Sharing.Remove(project.Id, member.Id)))), id: "person-remove"),
    };

    /// Once the menu it was chosen from has closed.
    private void Later(Action action) => shell.DispatcherQueue.TryEnqueue(() => action());

    private void Rename(Member member, Button at)
    {
        var flyout = new Flyout();
        var name = new TextBox { Text = member.Name, Width = 200 }.Id("person-new-name", "New name");
        void Save()
        {
            flyout.Hide();
            if (name.Text.Trim().Length > 0) model.UpdatePerson(member with { Name = name.Text.Trim() });
        }
        name.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            Save();
        };
        flyout.Content = Ui.Row(8, name, Ui.Button("Rename", Save, accent: true).Id("person-rename-save"));
        flyout.ShowAt(at);
        name.SelectAll();
    }
}
