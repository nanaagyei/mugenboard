using System.Runtime.InteropServices;
using OpenBoard.Core;

namespace OpenBoard.App;

/// Mugen's icon beside the clock. A click opens Mugen; its menu has what is due today. The menu is
/// Windows' own, so keys, screen readers, and every screen's scale work as people know them.
internal sealed unsafe partial class TrayIcon : IDisposable
{
    private const uint Called = 0x8001;
    private const uint ContextMenu = 0x007B, Selected = 0x0400, KeySelected = 0x0401, NoticeClicked = 0x0405;
    private const uint Add = 0, Modify = 1, Delete = 2, SetVersion = 4;
    private const uint HasMessage = 0x01, HasIcon = 0x02, HasTip = 0x04, HasNotice = 0x10, ShowsTip = 0x80;
    private const uint Version4 = 4, OwnPicture = 4;
    private const uint Grayed = 0x01, Separator = 0x0800;
    private const uint RightButton = 0x02, UpFromPoint = 0x20, ReturnsChoice = 0x0100;
    private const uint ToolWindow = 0x80, Popup = 0x80000000;
    private const int WindowProcedure = -4;
    private const uint QuickAdd = 1, Open = 2, Quit = 3, More = 4, FirstTask = 100;

    private delegate nint Procedure(nint window, uint message, nint wParam, nint lParam);

    private readonly MainWindow shell;
    // A window of its own, never seen: the menu needs one in front, and Mugen's should stay where it is.
    private readonly nint window;
    private readonly nint previous;
    private readonly Procedure procedure;
    // Explorer says this when it starts, and has forgotten every icon.
    private readonly uint taskbarCreated = RegisterWindowMessage("TaskbarCreated");
    private nint picture;
    private bool isMenuOpen;

    public TrayIcon(MainWindow shell)
    {
        this.shell = shell;
        procedure = Received;
        window = CreateWindowEx(ToolWindow, "Static", "Mugen tray", Popup, 0, 0, 0, 0, 0, 0, 0, 0);
        previous = GetWindowLongPtr(window, WindowProcedure);
        SetWindowLongPtr(window, WindowProcedure, Marshal.GetFunctionPointerForDelegate(procedure));
        Refresh();
    }

    /// Windows took the icon. At sign-in the taskbar may not be there yet; it calls when it is.
    public bool IsShown { get; private set; }

    public void Refresh()
    {
        AppIcon.Destroy(picture);
        picture = AppIcon.LoadSmall(shell.Settings, window);
        var data = Data();
        // Explorer also calls when the screen's scale changed, and then the icon is still there.
        ShellNotifyIcon(Delete, &data);
        data.Flags = HasMessage | HasIcon | HasTip | ShowsTip;
        data.Message = Called;
        data.Icon = picture;
        Write("Mugen", data.Tip, 128);
        IsShown = picture != 0 && ShellNotifyIcon(Add, &data);
        data.Version = Version4;
        if (IsShown) ShellNotifyIcon(SetVersion, &data);
        Program.Log($"tray icon {(IsShown ? "shown" : "refused")}");
    }

    public void SayStillOpen()
    {
        var data = Data();
        data.Flags = HasNotice;
        data.NoticeFlags = OwnPicture;
        data.NoticeIcon = picture;
        Write("Mugen is still open", data.NoticeTitle, 64);
        Write("It stays here, beside the clock. To close it, right-click its icon and choose Quit.", data.Notice, 256);
        ShellNotifyIcon(Modify, &data);
    }

    private NotifyIconData Data() => new() { Size = (uint)sizeof(NotifyIconData), Window = window, Id = 1 };

    private static void Write(string text, ushort* place, int length)
    {
        for (var index = 0; index < Math.Min(text.Length, length - 1); index++) place[index] = text[index];
    }

    private nint Received(nint handle, uint message, nint wParam, nint lParam)
    {
        try
        {
            if (message == taskbarCreated)
            {
                Refresh();
                if (!IsShown) shell.TrayIconLost();
                return 0;
            }
            if (message == Called)
            {
                switch ((uint)(lParam & 0xFFFF))
                {
                    case Selected or KeySelected or NoticeClicked: Later(shell.ComeForward); break;
                    case ContextMenu: ShowMenu((short)(wParam & 0xFFFF), (short)((wParam >> 16) & 0xFFFF)); break;
                }
                return 0;
            }
        }
        catch (Exception error)
        {
            // Windows called this: an error can't go any further up.
            Program.Log($"tray: {error}");
            return 0;
        }
        return CallWindowProc(previous, handle, message, wParam, lParam);
    }

    private void Later(Action action) => shell.DispatcherQueue.TryEnqueue(() => { if (!shell.IsClosing) action(); });

    private void ShowMenu(int x, int y)
    {
        if (isMenuOpen || shell.IsClosing) return;
        var today = TrayMenu.Of(shell.Model);
        var tasks = today.Late.Concat(today.Today).ToList();
        var menu = CreatePopupMenu();
        isMenuOpen = true;
        try
        {
            void Line() => AppendMenu(menu, Separator, 0, null);
            void Tasks(string title, IReadOnlyList<TrayTask> some, int first)
            {
                if (some.Count == 0) return;
                AppendMenu(menu, Grayed, 0, title);
                for (var index = 0; index < some.Count; index++) AppendMenu(menu, 0, FirstTask + (uint)(first + index), some[index].Text);
            }
            Tasks("Late", today.Late, 0);
            Tasks("Today", today.Today, today.Late.Count);
            if (tasks.Count == 0) AppendMenu(menu, Grayed, 0, "Nothing due today");
            if (today.More > 0) AppendMenu(menu, 0, More, $"{today.More} more…");
            Line();
            AppendMenu(menu, 0, QuickAdd, "Quick Add…");
            AppendMenu(menu, 0, Open, "Open Mugen");
            SetMenuDefaultItem(menu, Open, 0);
            Line();
            AppendMenu(menu, 0, Quit, "Quit");
            FollowTheme();
            // Otherwise a click elsewhere doesn't close it.
            SetForegroundWindow(window);
            var choice = (uint)TrackPopupMenuEx(menu, RightButton | UpFromPoint | ReturnsChoice, x, y, window, 0);
            PostMessage(window, 0, 0, 0);
            Choose(choice, tasks);
        }
        finally
        {
            isMenuOpen = false;
            DestroyMenu(menu);
        }
    }

    private void Choose(uint choice, List<TrayTask> tasks)
    {
        switch (choice)
        {
            case 0: break;
            case QuickAdd: Later(shell.ShowQuickAdd); break;
            case Open: Later(shell.ComeForward); break;
            case Quit: Later(shell.Quit); break;
            default:
                // Like a reminder: the item, or Home when it's gone meanwhile or there are more.
                var id = choice >= FirstTask ? tasks[(int)(choice - FirstTask)].Id : "";
                Later(() =>
                {
                    shell.Model.OpenReminder(id);
                    shell.ComeForward();
                });
                break;
        }
    }

    /// Windows draws menus light unless it's asked. It has no documented way to; this one has been the
    /// same since Windows 10 1903, and without it the menu is only light.
    private static void FollowTheme()
    {
        try
        {
            SetPreferredAppMode(Ui.IsDark ? 2 : 3);
            FlushMenuThemes();
        }
        catch (Exception error) when (error is EntryPointNotFoundException or DllNotFoundException)
        {
        }
    }

    public void Dispose()
    {
        var data = Data();
        ShellNotifyIcon(Delete, &data);
        IsShown = false;
        DestroyWindow(window);
        AppIcon.Destroy(picture);
        picture = 0;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct NotifyIconData
    {
        public uint Size;
        public nint Window;
        public uint Id, Flags, Message;
        public nint Icon;
        public fixed ushort Tip[128];
        public uint State, StateMask;
        public fixed ushort Notice[256];
        public uint Version;
        public fixed ushort NoticeTitle[64];
        public uint NoticeFlags;
        public Guid Item;
        public nint NoticeIcon;
    }

    [LibraryImport("shell32.dll", EntryPoint = "Shell_NotifyIconW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool ShellNotifyIcon(uint what, NotifyIconData* data);

    [LibraryImport("user32.dll", EntryPoint = "RegisterWindowMessageW", StringMarshalling = StringMarshalling.Utf16)]
    private static partial uint RegisterWindowMessage(string name);

    [LibraryImport("user32.dll", EntryPoint = "CreateWindowExW", StringMarshalling = StringMarshalling.Utf16)]
    private static partial nint CreateWindowEx(uint extended, string kind, string title, uint style, int x, int y, int width, int height,
        nint parent, nint menu, nint instance, nint parameter);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DestroyWindow(nint window);

    [LibraryImport("user32.dll")]
    private static partial nint CreatePopupMenu();

    [LibraryImport("user32.dll", EntryPoint = "AppendMenuW", StringMarshalling = StringMarshalling.Utf16)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool AppendMenu(nint menu, uint flags, nuint id, string? text);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetMenuDefaultItem(nint menu, uint item, uint byPosition);

    [LibraryImport("user32.dll")]
    private static partial int TrackPopupMenuEx(nint menu, uint flags, int x, int y, nint window, nint parameters);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DestroyMenu(nint menu);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetForegroundWindow(nint window);

    [LibraryImport("user32.dll", EntryPoint = "PostMessageW")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool PostMessage(nint window, uint message, nint wParam, nint lParam);

    [LibraryImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    private static partial nint GetWindowLongPtr(nint window, int index);

    [LibraryImport("user32.dll", EntryPoint = "SetWindowLongPtrW")]
    private static partial nint SetWindowLongPtr(nint window, int index, nint value);

    [LibraryImport("user32.dll", EntryPoint = "CallWindowProcW")]
    private static partial nint CallWindowProc(nint procedure, nint window, uint message, nint wParam, nint lParam);

    [LibraryImport("uxtheme.dll", EntryPoint = "#135")]
    private static partial int SetPreferredAppMode(int mode);

    [LibraryImport("uxtheme.dll", EntryPoint = "#136")]
    private static partial void FlushMenuThemes();
}
