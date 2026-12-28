using Microsoft.Windows.AppNotifications;
using Microsoft.Windows.AppNotifications.Builder;
using OpenBoard.Core;

namespace OpenBoard.App;

/// Windows notifications about the Inbox. A click opens the item in this window.
internal sealed class Notices : IDisposable
{
    private const string TaskKey = "task";
    private readonly MainWindow shell;
    private bool isRegistered;

    public Notices(MainWindow shell)
    {
        this.shell = shell;
        shell.Model.Told += Show;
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

    private void Show(InboxNotice notice)
    {
        try
        {
            if (!Register()) return;
            AppNotificationManager.Default.Show(new AppNotificationBuilder().AddArgument(TaskKey, notice.TaskId)
                .AddText(notice.Title).AddText(notice.Body).BuildNotification());
        }
        catch (Exception error)
        {
            // The Inbox has it all the same.
            Program.Log($"notification: {error.Message}");
        }
    }

    private void Clicked(AppNotificationManager sender, AppNotificationActivatedEventArgs args)
    {
        if (!args.Arguments.TryGetValue(TaskKey, out var taskId)) return;
        shell.DispatcherQueue.TryEnqueue(() =>
        {
            shell.Model.OpenNotice(taskId);
            shell.ComeForward();
        });
    }

    public void Dispose()
    {
        shell.Model.Told -= Show;
        if (!isRegistered) return;
        try { AppNotificationManager.Default.Unregister(); }
        catch (Exception error) { Program.Log($"notification: {error.Message}"); }
    }
}
