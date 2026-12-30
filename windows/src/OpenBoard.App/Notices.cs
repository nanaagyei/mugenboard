using Microsoft.Windows.AppNotifications;
using Microsoft.Windows.AppNotifications.Builder;
using OpenBoard.Core;

namespace OpenBoard.App;

/// Windows notifications about the Inbox, due dates, and weekly limits. A click opens the item in this window.
internal sealed class Notices : IDisposable
{
    private const string TaskKey = "task", ActionKey = "action";
    private const string Due = "due", Done = "done", Tomorrow = "tomorrow", Limits = "limits";
    private readonly MainWindow shell;
    private bool isRegistered;

    public Notices(MainWindow shell)
    {
        this.shell = shell;
        shell.Model.Told += Show;
        shell.Model.Reminded += Show;
        shell.Model.UsageTold += Show;
    }

    /// Only once there is something to show: it registers Mugen with Windows for this person.
    private bool Register()
    {
        if (isRegistered) return true;
        if (!AppNotificationManager.IsSupported()) return false;
        AppNotificationManager.Default.NotificationInvoked += Clicked;
        AppNotificationManager.Default.Register();
        return isRegistered = true;
    }

    private void Show(InboxNotice notice) =>
        Show(new AppNotificationBuilder().AddArgument(TaskKey, notice.TaskId).AddText(notice.Title).AddText(notice.Body));

    private void Show(string usage) =>
        Show(new AppNotificationBuilder().AddArgument(TaskKey, "").AddArgument(ActionKey, Limits).AddText("Weekly limit").AddText(usage));

    private void Show(Reminder reminder)
    {
        var note = new AppNotificationBuilder().AddArgument(TaskKey, reminder.TaskId).AddArgument(ActionKey, Due)
            .AddText(reminder.Title).AddText(reminder.Body);
        void Button(string title, string action) =>
            note.AddButton(new AppNotificationButton(title).AddArgument(TaskKey, reminder.TaskId).AddArgument(ActionKey, action));
        Button("Open", Due);
        if (reminder.TaskId.Length > 0) Button("Done", Done);
        if (reminder.CanPostpone) Button("Tomorrow", Tomorrow);
        Show(note);
    }

    private void Show(AppNotificationBuilder note)
    {
        try
        {
            if (Register()) AppNotificationManager.Default.Show(note.BuildNotification());
        }
        catch (Exception error)
        {
            // The Inbox and the board have it all the same.
            Program.Log($"notification: {error.Message}");
        }
    }

    private void Clicked(AppNotificationManager sender, AppNotificationActivatedEventArgs args)
    {
        if (!args.Arguments.TryGetValue(TaskKey, out var taskId)) return;
        var action = args.Arguments.TryGetValue(ActionKey, out var chosen) ? chosen : "";
        shell.DispatcherQueue.TryEnqueue(() =>
        {
            switch (action)
            {
                // These two leave the person where they are.
                case Done: shell.Model.FinishReminded(taskId); return;
                case Tomorrow: shell.Model.Postpone(taskId); return;
                case Due: shell.Model.OpenReminder(taskId); break;
                case Limits: shell.Model.Destination = Destination.Agents; break;
                default: shell.Model.OpenNotice(taskId); break;
            }
            shell.ComeForward();
        });
    }

    public void Dispose()
    {
        shell.Model.Told -= Show;
        shell.Model.Reminded -= Show;
        shell.Model.UsageTold -= Show;
        if (!isRegistered) return;
        try { AppNotificationManager.Default.Unregister(); }
        catch (Exception error) { Program.Log($"notification: {error.Message}"); }
    }
}
