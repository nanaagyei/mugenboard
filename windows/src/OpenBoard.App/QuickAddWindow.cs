using System.Runtime.InteropServices;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using OpenBoard.Core;
using Windows.Graphics;
using Windows.System;

namespace OpenBoard.App;

/// One line that becomes a work item, in a small window over whatever is in front. Enter adds, Esc
/// closes, and the window from before is in front again; Mugen's own stays where it is.
internal sealed partial class QuickAddWindow : Window
{
    private const double WindowWidth = 560;
    private readonly QuickAdd quick;
    private readonly nint before;
    private readonly nint handle;
    private readonly TextBox line = new() { PlaceholderText = "Fix header #WEB !high tomorrow *Bug", FontSize = 16 };
    private readonly FlowPanel chips = new() { Spacing = 6 };
    private readonly TextBlock hint = Ui.Text("", 13, null, Ui.TextSecondary, wrap: true);
    private readonly TextBlock unrecognized = Ui.Text("", 13, null, Ui.TextSecondary, wrap: true);
    private readonly StackPanel body;
    private bool wasInFront;
    private bool isClosing;

    public QuickAddWindow(MainWindow shell)
    {
        quick = new QuickAdd(shell.Model);
        before = GetForegroundWindow();
        handle = WinRT.Interop.WindowNative.GetWindowHandle(this);
        Title = "Quick Add";
        AppIcon.Apply(this, shell.Settings);
        AppWindow.IsShownInSwitchers = false;
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.IsResizable = presenter.IsMaximizable = presenter.IsMinimizable = false;
            presenter.IsAlwaysOnTop = true;
            presenter.SetBorderAndTitleBar(true, false);
        }

        line.Id("quick-add-line", "Quick Add");
        chips.Id("quick-add-chips");
        hint.Id("quick-add-hint");
        unrecognized.Id("quick-add-unrecognized");
        AutomationProperties.SetLiveSetting(hint, AutomationLiveSetting.Polite);
        body = Ui.Column(10, line, chips, Ui.Column(2, hint, unrecognized));
        body.Padding = new Thickness(16);
        body.VerticalAlignment = VerticalAlignment.Top;
        var root = new Grid { Background = Ui.SolidBase, RequestedTheme = Ui.IsDark ? ElementTheme.Dark : ElementTheme.Light, Children = { body } };
        // As tall as it needs to be, also while the window is still smaller.
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Content = root;

        var isComposing = Ui.TrackComposition(line);
        line.TextChanged += (_, _) => Read();
        line.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Enter || isComposing()) return;
            e.Handled = true;
            if (quick.Line != line.Text) Read();
            if (quick.Add()) Finish();
            else Show();
        };
        root.PreviewKeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Escape || isComposing()) return;
            e.Handled = true;
            Finish();
        };
        line.Loaded += (_, _) => line.Focus(FocusState.Programmatic);
        body.SizeChanged += (_, _) => Fit();
        Activated += (_, e) =>
        {
            if (e.WindowActivationState != WindowActivationState.Deactivated) wasInFront = true;
            // Nothing typed, nothing lost: it doesn't stay on top of what the person went on to.
            else if (wasInFront && !isClosing && line.Text.Length == 0) DispatcherQueue.TryEnqueue(CloseOnce);
        };
        Closed += (_, _) => isClosing = true;
        Read();
        Place();
    }

    public void ComeForward()
    {
        Activate();
        Program.BringToFront(this);
        line.Focus(FocusState.Programmatic);
    }

    private void Read()
    {
        quick.Read(line.Text);
        Show();
    }

    private void Show()
    {
        chips.Children.Clear();
        foreach (var piece in quick.Draft?.Pieces.Where(piece => piece.IsChip) ?? Enumerable.Empty<QuickPiece>())
        {
            var text = Ui.Row(6, Ui.Text(piece.Label, 13), Ui.Icon("\uE711", 10, Ui.TextSecondary));
            var chip = new Button { Content = text, Padding = new Thickness(10, 3, 8, 4), CornerRadius = new CornerRadius(12) }
                .Id($"quick-add-chip-{piece.Kind}", $"{piece.Label}. Keep “{quick.Word(piece)}” in the title")
                .Tip("Keep this word in the title");
            chip.Click += (_, _) =>
            {
                quick.Keep(piece);
                Show();
                line.Focus(FocusState.Programmatic);
            };
            chips.Children.Add(chip);
        }
        chips.Visibility = chips.Children.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        hint.Text = quick.Hint;
        hint.Foreground = quick.Problem is null ? Ui.TextSecondary : Ui.Critical;
        unrecognized.Text = quick.Unrecognized ?? "";
        unrecognized.Visibility = unrecognized.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    /// In the upper part of the screen the person is looking at.
    private void Place()
    {
        var screen = before == 0 ? DisplayArea.Primary : DisplayArea.GetFromWindowId(Win32Interop.GetWindowIdFromWindow(before), DisplayAreaFallback.Primary);
        var area = screen.WorkArea;
        // On that screen first: the scale to size it by is the screen's.
        AppWindow.Move(new PointInt32(area.X + area.Width / 4, area.Y + area.Height / 4));
        var width = Math.Min(area.Width, (int)Math.Ceiling(WindowWidth * Scale));
        AppWindow.ResizeClient(new SizeInt32(width, (int)Math.Ceiling(120 * Scale)));
        AppWindow.Move(new PointInt32(area.X + (area.Width - width) / 2, area.Y + area.Height / 4));
    }

    private double Scale => Math.Max(1, GetDpiForWindow(handle) / 96.0);

    /// Goes by the window's real frame: `ResizeClient` counts a title bar this window doesn't have. And
    /// not by `root`, which is never less tall than what is in it, however small the window is.
    private void Fit()
    {
        if (body.ActualHeight <= 0 || !GetWindowRect(handle, out var window) || !GetClientRect(handle, out var client)) return;
        var frame = window.Bottom - window.Top - (client.Bottom - client.Top);
        var height = (int)Math.Ceiling(body.ActualHeight * Scale) + frame;
        if (height != window.Bottom - window.Top) AppWindow.Resize(new SizeInt32(window.Right - window.Left, height));
    }

    private void Finish()
    {
        // While this window is still in front it may say who comes next; closed first, Windows picks.
        if (before != 0) SetForegroundWindow(before);
        CloseOnce();
    }

    private void CloseOnce()
    {
        if (isClosing) return;
        isClosing = true;
        Close();
    }

    [LibraryImport("user32.dll")]
    private static partial nint GetForegroundWindow();

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetForegroundWindow(nint window);

    [LibraryImport("user32.dll")]
    private static partial uint GetDpiForWindow(nint window);

    [StructLayout(LayoutKind.Sequential)]
    private struct Edges
    {
        public int Left, Top, Right, Bottom;
    }

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetWindowRect(nint window, out Edges edges);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetClientRect(nint window, out Edges edges);
}
