using System.Runtime.InteropServices;
using Microsoft.UI.Xaml;
using OpenBoard.Core;

namespace OpenBoard.App;

/// The shortcut Windows tells Mugen about whichever app is in front, while its window exists, minimized
/// too. A combination belongs to the first program that asks, and Windows doesn't say to which.
internal sealed partial class GlobalShortcut : IDisposable
{
    private const int Id = 1;
    private const uint HotKeyMessage = 0x0312;
    private const uint Alt = 1, Control = 2, Shift = 4, NoRepeat = 0x4000;
    private const uint Space = 0x20, T = 0x54;
    private const int WindowProcedure = -4;

    private delegate nint Procedure(nint window, uint message, nint wParam, nint lParam);

    private readonly nint window;
    private readonly Action pressed;
    private readonly nint previous;
    // Windows keeps calling it until the window is gone, so it's never collected.
    private static Procedure? procedure;
    private bool isRegistered;

    public GlobalShortcut(Window owner, Action pressed)
    {
        window = WinRT.Interop.WindowNative.GetWindowHandle(owner);
        this.pressed = pressed;
        previous = GetWindowLongPtr(window, WindowProcedure);
        procedure = Received;
        SetWindowLongPtr(window, WindowProcedure, Marshal.GetFunctionPointerForDelegate(procedure));
    }

    /// Another program has the chosen combination, or a second Mugen does.
    public bool IsTaken { get; private set; }

    public void Use(QuickAddShortcut shortcut)
    {
        Release();
        (uint Modifiers, uint Key)? keys = shortcut switch
        {
            QuickAddShortcut.CtrlShiftSpace => (Control | Shift, Space),
            QuickAddShortcut.CtrlAltSpace => (Control | Alt, Space),
            QuickAddShortcut.CtrlAltT => (Control | Alt, T),
            _ => null,
        };
        isRegistered = keys is { } wanted && RegisterHotKey(window, Id, wanted.Modifiers | NoRepeat, wanted.Key);
        IsTaken = keys is not null && !isRegistered;
        if (IsTaken) Program.Log($"shortcut {shortcut.Title()} is taken");
    }

    private void Release()
    {
        if (isRegistered) UnregisterHotKey(window, Id);
        isRegistered = false;
    }

    private nint Received(nint handle, uint message, nint wParam, nint lParam)
    {
        if (message != HotKeyMessage || wParam != Id) return CallWindowProc(previous, handle, message, wParam, lParam);
        pressed();
        return 0;
    }

    public void Dispose() => Release();

    [LibraryImport("user32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool RegisterHotKey(nint window, int id, uint modifiers, uint key);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool UnregisterHotKey(nint window, int id);

    [LibraryImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    private static partial nint GetWindowLongPtr(nint window, int index);

    [LibraryImport("user32.dll", EntryPoint = "SetWindowLongPtrW")]
    private static partial nint SetWindowLongPtr(nint window, int index, nint value);

    [LibraryImport("user32.dll", EntryPoint = "CallWindowProcW")]
    private static partial nint CallWindowProc(nint procedure, nint window, uint message, nint wParam, nint lParam);
}
