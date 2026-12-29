using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using OpenBoard.Core;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.System;

namespace OpenBoard.App;

internal static class DependencyView
{
    public static FrameworkElement Page(AppModel model, string project)
    {
        var canvas = new Map { Background = Ui.Transparent, IsTabStop = true }.Id("dependency-canvas", "Dependencies");
        var status = Ui.Caption("").Id("dependency-status");
        AutomationProperties.SetLiveSetting(status, AutomationLiveSetting.Polite);
        CanvasFrame? frame = null;
        bool dragging = false;
        void Send(string action, Point point = default)
        {
            frame = model.Attempt(() => model.Store.Dependencies(project, action, point.X, point.Y, canvas.ActualWidth, canvas.ActualHeight));
            if (frame is null) return;
            if (action == "copy")
            {
                var data = new DataPackage();
                data.SetText(frame.Text);
                Clipboard.SetContent(data);
            }
            if (action == "open" && frame.SelectedId.Length > 0) model.SelectedTaskId = frame.SelectedId;
            status.Text = frame.Message;
            AutomationProperties.SetHelpText(canvas, frame.Message);
            Draw(canvas, frame);
            if (action is "connect" or "release" || action.StartsWith("remove-", StringComparison.Ordinal)) model.ReloadTasks();
        }

        var links = new DropDownButton { Content = "Links" }.Id("dependency-links");
        links.Flyout = Ui.LazyMenu(() =>
        {
            var menu = Ui.Menu(Ui.Item("Start blocking link", () => Send("link")), Ui.Item("Connect to selection", () => Send("connect")), Ui.Item("Cancel link", () => Send("cancel")));
            if (frame is not null)
                foreach (var (label, i) in frame.Removals.Select((label, i) => (label, i)))
                    menu.Items.Add(Ui.Item($"Remove {label}", () => Send($"remove-{i}")));
            return menu;
        });
        var tools = Ui.Row(6, Ui.Button("−", () => Send("out")), Ui.Button("+", () => Send("in")), Ui.Button("Tidy Up", () => Send("tidy")),
            Ui.Button("Copy as Mermaid", () => Send("copy")), links, Ui.Button("Open", () => Send("open")));
        canvas.Loaded += (_, _) => { Send("load"); canvas.Focus(FocusState.Programmatic); };
        canvas.SizeChanged += (_, e) =>
        {
            canvas.Clip = new RectangleGeometry { Rect = new Rect(0, 0, e.NewSize.Width, e.NewSize.Height) };
            Send("frame");
        };
        canvas.PointerPressed += (_, e) =>
        {
            canvas.Focus(FocusState.Pointer);
            dragging = canvas.CapturePointer(e.Pointer);
            Send("press", e.GetCurrentPoint(canvas).Position);
        };
        canvas.PointerMoved += (_, e) => { if (dragging) Send("drag", e.GetCurrentPoint(canvas).Position); };
        canvas.PointerReleased += (_, e) =>
        {
            dragging = false;
            canvas.ReleasePointerCapture(e.Pointer);
            Send("release", e.GetCurrentPoint(canvas).Position);
        };
        canvas.PointerCaptureLost += (_, _) => dragging = false;
        canvas.KeyDown += (_, e) =>
        {
            var shift = Microsoft.UI.Input.InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);
            var op = e.Key switch
            {
                VirtualKey.Left => shift ? "move-left" : "previous",
                VirtualKey.Right => shift ? "move-right" : "next",
                VirtualKey.Up => shift ? "move-up" : "previous",
                VirtualKey.Down => shift ? "move-down" : "next",
                VirtualKey.Enter => "open",
                VirtualKey.Escape => "cancel",
                _ => null,
            };
            if (op is not null) { e.Handled = true; Send(op); }
        };
        return Ui.Rows("auto,*", Ui.Column(6, tools, status, Ui.Caption("Drag a dot to link · Arrows select · Shift + arrows move · Bold lines show the longest open chain")).Margin(16, 8, 12, 8), canvas);
    }

    /// A plain canvas isn't there for a screen reader, though the keyboard works in it.
    private sealed partial class Map : Canvas
    {
        protected override AutomationPeer OnCreateAutomationPeer() => new FrameworkElementAutomationPeer(this);
    }

    private static void Draw(Canvas canvas, CanvasFrame frame)
    {
        canvas.Children.Clear();
        foreach (var edge in frame.Lines)
        {
            var path = new Polyline { Stroke = edge.Highlighted ? Ui.Accent : Ui.TextSecondary, StrokeThickness = edge.Highlighted ? 4 : 1.5, IsHitTestVisible = false };
            path.Points.Add(new Point(edge.X, edge.Y));
            var end = new Point(edge.EndX, edge.EndY);
            path.Points.Add(end);
            if (edge.Directed)
            {
                var angle = Math.Atan2(edge.EndY - edge.Y, edge.EndX - edge.X);
                foreach (var a in new[] { angle - 0.5, angle + 0.5 })
                {
                    path.Points.Add(new Point(end.X - Math.Cos(a) * 10, end.Y - Math.Sin(a) * 10));
                    path.Points.Add(end);
                }
            }
            canvas.Children.Add(path);
        }
        foreach (var node in frame.Boxes)
        {
            var card = new Border
            {
                Width = 196,
                Height = 68,
                Background = Ui.CardBackground,
                BorderBrush = node.Selected || node.Highlighted ? Ui.Accent : Ui.TextSecondary,
                BorderThickness = new Thickness(node.Selected ? 3 : 1),
                CornerRadius = new CornerRadius(9),
                Padding = new Thickness(9),
                Opacity = node.Dim ? 0.6 : 1,
                RenderTransform = new ScaleTransform { ScaleX = frame.Zoom, ScaleY = frame.Zoom },
                IsHitTestVisible = false,
                Child = Ui.Columns("*,auto", Ui.Column(3, Ui.Caption(node.Caption), Ui.BodyStrong(node.Title)), Ui.Dot(Ui.AccentColor, 11)),
            };
            Canvas.SetLeft(card, node.X);
            Canvas.SetTop(card, node.Y);
            canvas.Children.Add(card);
        }
    }
}
