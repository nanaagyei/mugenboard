using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using OpenBoard.Core;

namespace OpenBoard.App;

public static partial class Program
{
    public static Launch Launch { get; private set; } = null!;

    /// The `mugen://` link this was started with, when no window could take it.
    public static string? Link { get; private set; }

    /// Started by Windows at sign-in: the window stays out of the way.
    public static bool IsBackground { get; private set; }

    [STAThread]
    public static int Main(string[] args)
    {
        Launch = Launch.FromEnvironment();
        AppDomain.CurrentDomain.UnhandledException += (_, e) => Log($"fatal: {e.ExceptionObject}");
        Log("starting");
        if (args.FirstOrDefault(LinkDoor.IsLink) is { } link)
        {
            // Whoever clicked the link let this program come to the front; the open window needs that.
            AllowSetForegroundWindow(-1);
            if (Task.Run(() => LinkDoor.Send(Launch.StorePath, link)).GetAwaiter().GetResult()) return 0;
            Link = link;
        }
        else if (LoginStart.IsBackground(args))
        {
            // Opened before Windows got to it: that one stays as it is, and a second one isn't needed.
            if (Task.Run(() => LinkDoor.Send(Launch.StorePath, LinkDoor.IsThere)).GetAwaiter().GetResult()) return 0;
            IsBackground = true;
        }
        // With its icon in the tray Mugen may be open and out of sight: that one comes back, not a second one.
        else if (AppSettings.Load(Launch.SettingsPath).Bool(SettingKey.TrayIcon))
        {
            AllowSetForegroundWindow(-1);
            if (Task.Run(() => LinkDoor.Send(Launch.StorePath, LinkDoor.Show, 300)).GetAwaiter().GetResult()) return 0;
        }
        try
        {
            WinRT.ComWrappersSupport.InitializeComWrappers();
            Application.Start(start =>
            {
                SynchronizationContext.SetSynchronizationContext(new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread()));
                _ = new App();
            });
        }
        catch (Exception error)
        {
            Log($"fatal: {error}");
            throw;
        }
        return 0;
    }

    public static void BringToFront(Window window) => SetForegroundWindow(WinRT.Interop.WindowNative.GetWindowHandle(window));

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool AllowSetForegroundWindow(int process);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetForegroundWindow(nint window);

    public static void Log(string line)
    {
        if (Launch is not { IsTest: true } launch) return;
        try
        {
            File.AppendAllText(Path.Combine(Path.GetDirectoryName(launch.StorePath)!, "app.log"),
                $"{DateTime.Now:HH:mm:ss.fff} {line}{Environment.NewLine}");
        }
        catch (IOException)
        {
        }
    }
}

public sealed record Launch(string StorePath, string SettingsPath, bool IsTest, bool Seed, string? Assignments)
{
    public static Launch FromEnvironment()
    {
        var testStore = Environment.GetEnvironmentVariable("APP_STORE");
        if (!string.IsNullOrEmpty(testStore))
        {
            var full = Path.GetFullPath(testStore);
            var temp = Path.GetFullPath(Path.GetTempPath());
            if (!full.StartsWith(temp, StringComparison.OrdinalIgnoreCase))
            {
                throw new InvalidOperationException($"APP_STORE must be in the temp folder ({temp}); test runs never use real data.");
            }
            return new Launch(full, Path.Combine(Path.GetDirectoryName(full)!, "settings.json"), true,
                Environment.GetEnvironmentVariable("APP_SEED") == "1", Environment.GetEnvironmentVariable("APP_SET"));
        }
        var store = ProjectStore.DefaultPath();
        return new Launch(store, Path.Combine(Path.GetDirectoryName(store)!, "settings.json"), false, false, null);
    }

    public AppSettings LoadSettings() => IsTest ? AppSettings.ForTest(SettingsPath, Assignments) : AppSettings.Load(SettingsPath);
}
