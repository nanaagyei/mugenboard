using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using OpenBoard.Core;
using Windows.System;

namespace OpenBoard.App;

/// Small parts the sharing screens share.
internal static class SharingParts
{
    /// Where a new private repository is made. The project's name isn't told to GitHub.
    public const string NewRepository = "https://github.com/new?visibility=private";

    /// Shows the guide in the same dialog; `back` draws the step it was opened from again.
    public static Button Guide(AppModel model, SharingFrame frame, Action back) => Ui.Button("Step-by-Step Guide",
        () => frame.Show(GuideTitle, Steps(model), "Back", back)).Id("sharing-guide");

    public const string GuideTitle = "Share a Board with Your Team";

    /// How a team comes to work on one board, in the core's words.
    public static FrameworkElement Steps(AppModel model)
    {
        var guide = model.Sharing.Guide;
        var column = Ui.Column(10, Ui.Text(guide.About, wrap: true)).Id("sharing-guide-steps");
        foreach (var part in guide.Parts)
        {
            column.Children.Add(Ui.BodyStrong(part.Title).Margin(0, 8, 0, 0));
            for (var i = 0; i < part.Steps.Count; i++)
                column.Children.Add(Ui.Columns("28,*", Ui.Text($"{part.First + i}.", 14, null, Ui.TextSecondary), Ui.Text(part.Steps[i], wrap: true)));
        }
        column.Children.Add(Ui.BodyStrong("Good to know").Margin(0, 8, 0, 0));
        foreach (var note in guide.Notes) column.Children.Add(Aside(note));
        return column;
    }

    public static FontIcon Icon(SharedProject shared, double size) => shared.State switch
    {
        SharingState.UpToDate => Ui.Icon("\uE73E", size, Ui.Success),
        SharingState.Offline => Ui.Icon("\uEB55", size, Ui.TextSecondary),
        SharingState.Attention => Ui.Icon("\uE7BA", size, Ui.Caution),
        _ => Ui.Icon("\uE823", size, Ui.TextSecondary),
    };

    /// Has to be read wherever people share.
    public static Grid Warning(AppModel model) => Ui.Columns("auto,*", Ui.Icon("\uE7BA", 14, Ui.Caution).Margin(0, 2, 8, 0).Align(vertical: VerticalAlignment.Top),
        Ui.Text(model.Sharing.Warning, 12, null, Ui.TextSecondary, wrap: true).Id("sharing-warning"));

    public static TextBlock Aside(string text) => Ui.Text(text, 12, null, Ui.TextSecondary, wrap: true);

    /// The code two people compare.
    public static TextBlock Code(string code)
    {
        var shown = Ui.Text(code, 26, Microsoft.UI.Text.FontWeights.SemiBold, wrap: true).Id("sharing-code");
        shown.FontFamily = Ui.Mono;
        shown.HorizontalAlignment = HorizontalAlignment.Center;
        shown.TextAlignment = TextAlignment.Center;
        shown.IsTextSelectionEnabled = true;
        return shown;
    }

    /// The faces in the page header, and a few words when there is something to say. Opens People.
    public static Button? Header(AppModel model, Project project, bool compact)
    {
        if (model.Sharing.Of(project.Id) is not { } shared) return null;
        var row = Ui.Row(8);
        var speaksUp = shared.Asking > 0 || shared.State == SharingState.Attention;
        if (shared.State == SharingState.Attention) row.Children.Add(Icon(shared, 14));
        if (shared.Words.Length > 0 && (!compact || speaksUp))
            row.Children.Add(Ui.Text(shared.Words, 13, null, speaksUp ? Ui.TextPrimary : Ui.TextSecondary).Id("sharing-words"));
        row.Children.Add(PersonParts.Faces(model, shared, 22));
        return new Button { Content = row, MinHeight = 32, Padding = new Thickness(8, 4, 8, 4), Background = Ui.Transparent, BorderBrush = Ui.Transparent }
            .Tip($"Shared. {shared.Line}").Id("sharing-header", $"People. {shared.Line}")
            .Clicked(() => model.SharingSheet = new SharingSheet.People(project));
    }
}

/// A sharing dialog that goes from step to step, and stays open while something runs.
internal sealed class SharingFrame
{
    private readonly AppModel model;
    private readonly ContentControl body = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
    private readonly ContentControl status = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
    private Action? onPrimary;
    private Action? onSecondary;

    public ContentDialog Dialog { get; }
    public bool IsBusy { get; private set; }
    public bool IsClosed { get; private set; }

    public SharingFrame(AppModel model, string id, double width = 480)
    {
        this.model = model;
        Dialog = new ContentDialog
        {
            Content = Ui.Over(body, status, 560).Width(width + 14),
            // A click beside it would lose what is on its way.
            Tag = (Func<bool>)(() => !IsBusy),
        }.Id(id);
        Dialog.Resources["ContentDialogMaxWidth"] = width + 100;
        Dialog.Resources["ContentDialogMaxHeight"] = 760.0;
        Dialog.PrimaryButtonClick += (_, e) =>
        {
            e.Cancel = true;
            if (!IsBusy) onPrimary?.Invoke();
        };
        Dialog.SecondaryButtonClick += (_, e) =>
        {
            e.Cancel = true;
            if (!IsBusy) onSecondary?.Invoke();
        };
        Dialog.Closed += (_, _) => IsClosed = true;
    }

    public void Show(string title, UIElement content, string primary = "", Action? then = null, string secondary = "", Action? orElse = null,
        string close = "Cancel")
    {
        Dialog.Title = title;
        Dialog.PrimaryButtonText = primary;
        Dialog.SecondaryButtonText = secondary;
        Dialog.CloseButtonText = close;
        Dialog.DefaultButton = primary.Length > 0 ? ContentDialogButton.Primary : ContentDialogButton.Close;
        (onPrimary, onSecondary) = (then, orElse);
        Say(null);
        body.Content = content;
        TakeFocus(content);
    }

    /// Each step starts in its first field, or on its main button. Left on Cancel, the focus would also
    /// take the highlight from the main button.
    private void TakeFocus(UIElement content)
    {
        if (content is not FrameworkElement shown) return;
        void Take(object sender, RoutedEventArgs e)
        {
            shown.Loaded -= Take;
            FocusMain();
        }
        if (shown.IsLoaded) FocusMain();
        else shown.Loaded += Take;
    }

    private void FocusMain()
    {
        if (IsClosed || body.Content is not FrameworkElement shown) return;
        var field = FocusManager.FindFirstFocusableElement(shown) as TextBox;
        var main = Dialog.PrimaryButtonText.Length > 0 ? "PrimaryButton" : "CloseButton";
        ((Control?)field ?? Presenter.FindNamedDescendant(Dialog, main) as Control)?.Focus(FocusState.Programmatic);
    }

    public void Say(string? problem) => status.Content = problem is null ? null
        : Ui.Columns("auto,*", Ui.Icon("\uE7BA", 16, Ui.Caution).Margin(0, 0, 10, 0), Ui.Text(problem, wrap: true).Id("sharing-problem"));

    /// Runs something slow and says so meanwhile. True when it went well and the dialog is still there.
    public async Task<bool> Run(string said, Func<Task> work)
    {
        if (IsBusy) return false;
        IsBusy = true;
        status.Content = GitHubParts.Waiting(said);
        body.IsEnabled = Dialog.IsPrimaryButtonEnabled = Dialog.IsSecondaryButtonEnabled = false;
        string? problem = null;
        try { await work(); }
        catch (CoreException error) { problem = error.UserMessage; }
        IsBusy = false;
        model.Reload();
        // Closed meanwhile: a failure still has to be seen.
        if (IsClosed && problem is not null) model.ErrorMessage = problem;
        if (IsClosed) return false;
        body.IsEnabled = Dialog.IsPrimaryButtonEnabled = Dialog.IsSecondaryButtonEnabled = true;
        Say(problem);
        if (problem is not null) FocusMain();
        return problem is null;
    }
}

/// Sharing a project: where it's stored, inviting, letting in, joining, leaving, and what two people both
/// changed. Opening a link never joins by itself.
internal static class SharingDialogs
{
    /// How often a waiting dialog asks again whether this computer was let in.
    private static readonly TimeSpan AskEvery = TimeSpan.FromSeconds(10);

    public static ContentDialog? Build(MainWindow shell, SharingSheet sheet) => sheet switch
    {
        SharingSheet.People one => PeopleDialog.Build(shell, one.Project),
        SharingSheet.Share one => Share(shell.Model, one.Project),
        SharingSheet.Invite one => Invite(shell.Model, one.Project, one.ForMe),
        SharingSheet.LetIn one => LetIn(shell.Model, one.Project, one.Request),
        SharingSheet.Join one => Join(shell.Model, one.Link),
        SharingSheet.Joining one => Joining(shell.Model, one.Number),
        SharingSheet.Leave one => Leave(shell.Model, one.Project),
        SharingSheet.Both one => Both(shell.Model, one.Task, one.Clash),
        SharingSheet.Guide => Guide(shell.Model),
        _ => null,
    };

    /// The guide by itself, with the two ways to start.
    private static ContentDialog Guide(AppModel model)
    {
        var frame = new SharingFrame(model, "guide-dialog");
        void Join() => model.SharingSheet = new SharingSheet.Join("");
        if (model.SpaceProject is { } project && !model.IsShared(project))
            frame.Show(SharingParts.GuideTitle, SharingParts.Steps(model), $"Share {project.Name}…", () => model.ShowSharing(project),
                "Join a Shared Project…", Join, close: "Close");
        else frame.Show(SharingParts.GuideTitle, SharingParts.Steps(model), "Join a Shared Project…", Join, close: "Close");
        return frame.Dialog;
    }

    /// Enter in a field does what the main button does, unless an input method is still composing.
    private static TextBox Field(string id, string name, string text, string placeholder, Action enter)
    {
        var field = new TextBox { Header = name, Text = text, PlaceholderText = placeholder, IsSpellCheckEnabled = false }.Id(id, name);
        var isComposing = Ui.TrackComposition(field);
        field.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            if (!isComposing()) enter();
        };
        return field;
    }

    /// Where a project is to be stored, as typed. Only a relay has a password.
    private sealed record Place(string Address, string? Password = null);

    /// Your name and where it's stored, the check, what everyone will see, and the first invitation.
    private static ContentDialog Share(AppModel model, Project project)
    {
        var frame = new SharingFrame(model, "share-dialog");
        Choose(new(""));
        return frame.Dialog;

        FrameworkElement Step(int number, params UIElement?[] rest) =>
            Ui.Column(12, rest.Prepend(Ui.Caption($"Step {number} of 4").Id($"share-step-{number}")).ToArray());

        void Choose(Place typed, string typedName = "")
        {
            var isRelay = typed.Password is not null;
            TextBox? name = null;
            TextBox address = null!;
            PasswordBox password = null!;
            if (model.Profile.Name.Length == 0) name = Field("share-name", "Your name", typedName, "What others see", Go);
            address = isRelay ? Field("share-relay", "Relay", typed.Address, "https://relay.example.org", Go)
                : Field("share-address", "Repository", typed.Address, "https://… or git@example.org:team/board.git", Go);
            password = new PasswordBox { Header = "Password", Password = typed.Password ?? "", PlaceholderText = "Whoever runs the relay has it" }
                .Id("share-password", "Password");
            password.KeyDown += (_, e) =>
            {
                if (e.Key != VirtualKey.Enter) return;
                e.Handled = true;
                Go();
            };
            // Neither address is of use to the other, so nothing typed is kept.
            var ways = new SelectorBar();
            ways.Items.Add(new SelectorBarItem { Text = "Git repository" }.Id("share-way-git"));
            ways.Items.Add(new SelectorBarItem { Text = "Relay" }.Id("share-way-relay"));
            ways.SelectedItem = ways.Items[isRelay ? 1 : 0];
            ways.SelectionChanged += (_, _) =>
            {
                var wantsRelay = ways.SelectedItem == ways.Items[1];
                if (wantsRelay != isRelay) Choose(new("", wantsRelay ? "" : null));
            };
            frame.Show($"Share {project.Name}", Step(1,
                Ui.BodyStrong("Choose where it’s stored"),
                ways,
                Ui.Text(isRelay
                    ? "The project travels through a relay, a small server that you or someone you know runs. It passes everything on and can read none of it."
                    : "The project travels through a Git repository that you and the people you invite can write to. Make a new, empty, private one for it. What’s stored there is encrypted.", wrap: true),
                name, address,
                isRelay ? password : null,
                isRelay ? SharingParts.Aside("People you invite don’t need the password.")
                    : Ui.Button("New Repository on GitHub…", () => GitHubParts.OpenPage(SharingParts.NewRepository)).Id("share-new-repository"),
                SharingParts.Guide(model, frame,
                    () => Choose(new(address.Text, isRelay ? password.Password : null), name?.Text ?? ""))),
                "Continue", Go);

            void Go()
            {
                var wanted = new Place(address.Text.Trim(), isRelay ? password.Password.Trim() : null);
                if (name is not null && model.ProblemSavingName(name.Text) is { } wrong) frame.Say(wrong);
                else if (wanted.Address.Length == 0) frame.Say(isRelay ? "Enter the relay’s address." : "Enter the repository’s address.");
                else if (wanted.Password is "") frame.Say("Enter the relay’s password for new projects.");
                else _ = Check(wanted);
            }
        }

        async Task Check(Place place)
        {
            var isFine = place.Password is { } password
                ? await frame.Run("Asking the relay…", () => model.Sharing.CheckRelay(place.Address, password))
                : await frame.Run("Asking the repository, with your own Git sign-in…", () => model.Sharing.Check(place.Address));
            if (isFine) Explain(place);
        }

        void Explain(Place place) => frame.Show($"Share {project.Name}", Step(3,
            Ui.BodyStrong("What will be shared"),
            Ui.Text(model.Sharing.WhatIsShared(project.Id), wrap: true).Id("share-what"),
            SharingParts.Aside($"Stored in {place.Address}"),
            SharingParts.Warning(model)),
            "Share Project", () => _ = Send(place), "Back", () => Choose(place));

        async Task Send(Place place)
        {
            var isDone = await frame.Run("Encrypting and sending the project…", () => place.Password is { } password
                ? model.Sharing.ShareRelay(project.Id, place.Address, password) : model.Sharing.Share(project.Id, place.Address));
            if (isDone) Done();
        }

        void Done() => frame.Show($"{project.Name} Is Shared", Step(4,
            Ui.Text("Now invite someone. Each invitation is for one person, and you let them in yourself.", wrap: true)),
            "Invite Someone…", () => model.SharingSheet = new SharingSheet.Invite(project, ForMe: false), close: "Later");
    }

    /// Makes a link and shows it, once: it isn't kept anywhere.
    private static ContentDialog Invite(AppModel model, Project project, bool forMe)
    {
        var frame = new SharingFrame(model, "invite-dialog");
        var title = forMe ? "Add Another Computer" : $"Invite Someone to {project.Name}";
        frame.Show(title, new Grid(), close: "Cancel");
        frame.Dialog.Opened += (sender, e) => _ = Make();
        return frame.Dialog;

        async Task Make()
        {
            var link = "";
            if (!await frame.Run("Making a link…", async () => link = await model.Sharing.Invite(project.Id, forMe))) return;
            var shown = new TextBox { Text = link, IsReadOnly = true, FontFamily = Ui.Mono, FontSize = 12 }.Id("invite-link", "Invitation link");
            shown.GotFocus += (_, _) => shown.SelectAll();
            Ready();

            void Ready() => frame.Show(title, Ui.Column(12,
                Ui.Text(forMe ? "Open this link in Mugen on your other computer. It works once, within 7 days."
                    : "Send this link to one person. It works once, within 7 days."
                        + (model.Sharing.IsOnRelay(project.Id) ? "" : " They also need access to the repository: add them there."), wrap: true),
                shown,
                SharingParts.Aside(forMe
                    ? "When you open it there, you get a code. Compare it with the one here, then let that computer in under People. The link isn’t shown again."
                    : "When they open it, they get a code. Ask them for it by phone or in person, then let them in under People. The link isn’t shown again."),
                SharingParts.Guide(model, frame, Ready)),
                "Copy Link", Copy, "People…", () => model.SharingSheet = new SharingSheet.People(project), close: "Done");

            void Copy()
            {
                GitHubParts.Copy(link);
                frame.Dialog.PrimaryButtonText = "Copied";
            }
        }
    }

    /// Someone who asks to join: who they are here, after the codes were compared.
    private static ContentDialog LetIn(AppModel model, Project project, SharingRequest request)
    {
        var frame = new SharingFrame(model, "let-in-dialog", 440);
        var who = request.DisplayName;
        var inAlready = model.Sharing.People(project.Id)?.People.Select(person => person.Id).ToHashSet() ?? new();
        // People who are on the board by name only: this can be one of them.
        var others = request.Person is not null ? new List<Member>() : model.PeopleIn(project.Id).Where(member => !inAlready.Contains(member.Id)).ToList();
        var choice = new ComboBox { Header = "This is", HorizontalAlignment = HorizontalAlignment.Stretch }.Id("let-in-person", "This is");
        choice.Items.Add(new ComboBoxItem { Content = $"{who}, someone new" });
        foreach (var member in others) choice.Items.Add(new ComboBoxItem { Content = $"{member.Name}, already on the board", Tag = member.Id });
        choice.SelectedIndex = 1 + others.FindIndex(member => member.Name.Equals(request.Name, StringComparison.CurrentCultureIgnoreCase));
        frame.Show($"Let {who} In?", Ui.Column(12,
            Ui.Text($"Only if {who} reads you this same code from their screen:", wrap: true),
            SharingParts.Code(request.Code),
            others.Count > 0 ? choice : null,
            SharingParts.Aside(request.Person is not null ? "This is another computer of someone who is in already."
                : "They get the whole project, and everything that changes in it from now on.")),
            "Let In", () => _ = Open());
        return frame.Dialog;

        async Task Open()
        {
            var member = (choice.SelectedItem as ComboBoxItem)?.Tag as string;
            if (await frame.Run($"Letting {who} in…", () => model.Sharing.LetIn(project.Id, request.Code, member)))
                model.SharingSheet = new SharingSheet.People(project);
        }
    }

    /// From a link that was opened, or by pasting it.
    private static ContentDialog Join(AppModel model, string link)
    {
        var frame = new SharingFrame(model, "join-dialog");
        if (link.Length == 0) Paste("");
        else Read(link);
        return frame.Dialog;

        void Paste(string typed)
        {
            TextBox field = null!;
            field = Field("join-link", "Invitation", typed, "mugen://join#…", () => Read(field.Text));
            frame.Show("Join a Shared Project", Ui.Column(12, Ui.Text("Paste the invitation someone sent you.", wrap: true), field,
                    SharingParts.Guide(model, frame, () => Paste(field.Text))),
                "Continue", () => Read(field.Text));
        }

        void Read(string typed)
        {
            try { Confirm(typed.Trim(), model.Sharing.ReadLink(typed)); }
            catch (CoreException error)
            {
                Paste(typed);
                frame.Say(error.UserMessage);
            }
        }

        void Confirm(string wanted, SharingLink about)
        {
            TextBox name = null!;
            name = Field("join-name", "Your name", model.Profile.Name, "What the others see", Go);
            frame.Show("Join a Shared Project", Ui.Column(12,
                Ui.Subtitle(about.Project.Length == 0 ? "A shared project" : about.Project).Id("join-project"),
                Ui.Text($"{(about.From.Length == 0 ? "Someone" : about.From)} invites you to this project.", wrap: true).Id("join-from"),
                SharingParts.Aside($"Stored in {about.Address}"),
                name,
                SharingParts.Aside("Everyone in the project sees what you do in it and gets the files you attach. They see none of your other projects."),
                SharingParts.Warning(model)),
                "Ask to Join", Go);

            void Go()
            {
                if (model.ProblemSavingName(name.Text) is { } wrong) frame.Say(wrong);
                else _ = Ask(wanted);
            }
        }

        async Task Ask(string wanted)
        {
            var code = "";
            if (!await frame.Run("Asking to join…", async () => code = await model.Sharing.Join(wanted))) return;
            model.SharingSheet = model.Sharing.Projects.FirstOrDefault(one => one.Code == code) is { } asked ? new SharingSheet.Joining(asked.Number) : null;
        }
    }

    /// A project this computer asked to join, until it's here.
    private static ContentDialog Joining(AppModel model, string number)
    {
        var frame = new SharingFrame(model, "joining-dialog", 440);
        var clock = new DispatcherTimer { Interval = AskEvery };
        (string, string)? drawn = null;
        var isAsking = false;
        clock.Tick += (sender, e) => _ = AskAgain();
        frame.Dialog.Opened += (_, _) =>
        {
            model.Reloaded += Fill;
            clock.Start();
        };
        frame.Dialog.Closed += (_, _) =>
        {
            model.Reloaded -= Fill;
            clock.Stop();
        };
        Fill();
        return frame.Dialog;

        void Fill()
        {
            if (frame.IsClosed || frame.IsBusy) return;
            var shared = model.Sharing.Projects.FirstOrDefault(one => one.Number == number);
            if (shared?.ProjectId is { } arrived)
            {
                model.SharingSheet = null;
                model.Destination = Destination.Project(arrived);
                return;
            }
            if (shared is null)
            {
                model.SharingSheet = null;
                return;
            }
            if (drawn == (shared.Code, shared.Line)) return;
            drawn = (shared.Code, shared.Line);
            var line = SharingParts.Aside(shared.Line).Id("joining-line");
            var cancel = Ui.Button("Cancel Request…", () => { }).Id("joining-cancel");
            cancel.Click += (_, _) => Dialogs.ConfirmInline(cancel, "Cancel your request?", "To join later you need a new link.", "Cancel Request", () => _ = Forget());
            frame.Show($"Joining {shared.DisplayName}", shared.Code.Length == 0 ? Ui.Column(12, line, cancel) : Ui.Column(12,
                Ui.Text($"Tell {shared.Inviter} this code, by phone or in person:", wrap: true),
                SharingParts.Code(shared.Code),
                Ui.Text($"The project appears here once {shared.Inviter} lets you in. You can close this window.", wrap: true),
                line, cancel), close: "Close");
        }

        async Task AskAgain()
        {
            if (isAsking || frame.IsBusy) return;
            isAsking = true;
            // What is in the way is in the project's line.
            try { await model.Sharing.Sync(number); }
            catch (CoreException error) { Program.Log(error.Message); }
            isAsking = false;
            model.Reload();
        }

        async Task Forget()
        {
            if (await frame.Run("Canceling your request…", () => model.Sharing.ForgetRequest(number))) model.SharingSheet = null;
        }
    }

    /// Leaving, after asking what becomes of the project on this computer.
    private static ContentDialog Leave(AppModel model, Project project)
    {
        var frame = new SharingFrame(model, "leave-dialog", 560);
        if (model.Sharing.People(project.Id) is { } people) Ask(LeaveQuestion.Of(project.Name, people, model.Sharing.Of(project.Id)?.IsOut ?? false, model.Sharing.IsOnRelay(project.Id)));
        else frame.Show("This Project Isn’t Shared", new Grid(), close: "OK");
        return frame.Dialog;

        void Ask(LeaveQuestion question) => frame.Show(question.Title, Ui.Text(question.Detail, wrap: true).Id("leave-detail"),
            question.Keep ?? "", () => _ = Go(question, delete: false), question.Remove ?? "", () => _ = Go(question, delete: true),
            close: question.Keep is null ? "OK" : "Cancel");

        async Task Go(LeaveQuestion question, bool delete)
        {
            string? untold = null;
            var isDone = await frame.Run("Leaving…", async () =>
            {
                try { await model.Sharing.Leave(project.Id, delete, question.OnlyHere); }
                // Whoever can't tell the others may still stop here.
                catch (CoreException error) when (!question.OnlyHere && !frame.IsClosed) { untold = error.UserMessage; }
            });
            if (!isDone) return;
            if (untold is not null) Ask(LeaveQuestion.CouldNotTell(untold));
            else model.SharingSheet = null;
        }
    }

    /// What this person and someone else made of one field, side by side.
    private static ContentDialog Both(AppModel model, TaskItem task, SharingClash clash)
    {
        var frame = new SharingFrame(model, "both-dialog", 620);
        var sides = Ui.Columns("*,16,*", Side("Yours", "mine", clash.Mine, clash.MineCounts), null,
            Side($"From {clash.Who}", "theirs", clash.Theirs, !clash.MineCounts));
        frame.Show($"{clash.Who} changed the {clash.Field} too", Ui.Column(14,
            Ui.Caption(model.Identifier(task)),
            Ui.Text("You both changed it before seeing the other’s. The newest one is on the board. Both stay in History.", 13, null, Ui.TextSecondary, wrap: true),
            sides), close: "Decide Later");
        return frame.Dialog;

        FrameworkElement Side(string title, string id, string value, bool isOnBoard)
        {
            var text = Ui.Text(value.Length == 0 ? "Nothing" : value, wrap: true).Id($"both-{id}");
            text.IsTextSelectionEnabled = true;
            text.TextTrimming = TextTrimming.None;
            text.VerticalAlignment = VerticalAlignment.Top;
            var use = Ui.Button(isOnBoard ? "Keep This" : "Use This Instead", () =>
            {
                model.Settle(clash, task, swap: !isOnBoard);
                model.SharingSheet = null;
            }, accent: isOnBoard).Id($"both-use-{id}");
            return Ui.Column(8, Ui.Columns("*,auto", Ui.BodyStrong(title), isOnBoard ? Ui.Caption("On the board") : null),
                Ui.Card(new ScrollViewer { Content = text, Height = value.Length > 200 ? 260 : 90 }, padding: 10, radius: 6), use);
        }
    }
}
