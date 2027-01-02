using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using OpenBoard.Core;
using Point = Windows.Foundation.Point;

namespace OpenBoard.App;

/// Draws a diagram or table that the core laid out, in the theme's text color.
internal static class NoteDrawing
{
    private const double MaxHeight = 420;

    /// Shown smaller when there is less room, never larger.
    public static FrameworkElement View(Drawing drawing)
    {
        var canvas = new Canvas { Width = drawing.Width, Height = drawing.Height };
        foreach (var shape in drawing.Shapes) Add(canvas, shape);
        var view = new Viewbox
        {
            Child = canvas,
            MaxHeight = MaxHeight,
            Stretch = Stretch.Uniform,
            StretchDirection = StretchDirection.DownOnly,
            HorizontalAlignment = HorizontalAlignment.Left,
            Margin = new Thickness(0, 4, 0, 4),
        };
        AutomationProperties.SetName(view, drawing.Words);
        return view;
    }

    private static Brush Ink(double alpha)
    {
        var tone = Ui.IsDark ? (byte)0xFF : (byte)0;
        return Ui.Solid(Ui.Argb((byte)Math.Round(alpha * 255), tone, tone, tone));
    }

    private static (Brush Fill, Brush? Border) Colors(DrawnTone tone) => tone switch
    {
        // Behind words on a line, so the line doesn't run through them.
        DrawnTone.Page => (Ui.SolidLayer, null),
        DrawnTone.Node => (Ink(0.09), Ink(0.5)),
        DrawnTone.Group => (Ink(0.04), Ink(0.2)),
        DrawnTone.Head => (Ink(0.09), null),
        _ => (Ui.Solid(Ui.Argb(0x38, 0xFF, 0xCC, 0)), Ink(0.25)),
    };

    private static void Add(Canvas canvas, DrawnShape shape)
    {
        switch (shape.Kind)
        {
            case DrawnKind.Box:
                {
                    var (fill, border) = Colors(shape.Tone);
                    var radius = Math.Min(shape.Radius, Math.Min(shape.Width, shape.Height) / 2);
                    var box = new Rectangle
                    {
                        Width = shape.Width,
                        Height = shape.Height,
                        RadiusX = radius,
                        RadiusY = radius,
                        Fill = fill,
                        Stroke = border,
                        StrokeThickness = border is null ? 0 : 1,
                    };
                    Canvas.SetLeft(box, shape.X);
                    Canvas.SetTop(box, shape.Y);
                    canvas.Children.Add(box);
                    break;
                }
            case DrawnKind.Polygon:
                {
                    var (fill, border) = Colors(shape.Tone);
                    canvas.Children.Add(new Polygon { Points = Points(shape.Points), Fill = fill, Stroke = border, StrokeThickness = border is null ? 0 : 1 });
                    break;
                }
            case DrawnKind.Line when shape.Points.Count > 1:
                {
                    var (alpha, width) = shape.Stroke switch
                    {
                        DrawnStroke.Faint => (0.25, 1.0),
                        DrawnStroke.Thick => (0.75, 2.6),
                        _ => (0.65, 1.3),
                    };
                    var ink = Ink(alpha);
                    var line = new Microsoft.UI.Xaml.Shapes.Path { Data = Trace(shape), Stroke = ink, StrokeThickness = width };
                    // In widths of the line.
                    if (shape.Stroke == DrawnStroke.Dashed) line.StrokeDashArray = new DoubleCollection { 3, 3 };
                    canvas.Children.Add(line);
                    Mark(canvas, shape.Start, shape.Points[1], shape.Points[0], ink);
                    Mark(canvas, shape.End, shape.Points[^2], shape.Points[^1], ink);
                    break;
                }
            case DrawnKind.Text:
                {
                    var words = new TextBlock
                    {
                        Text = shape.Text,
                        FontSize = shape.Size,
                        FontWeight = shape.IsBold ? FontWeights.SemiBold : FontWeights.Normal,
                        Foreground = shape.IsDim ? Ui.TextSecondary : Ui.TextPrimary,
                    };
                    words.Measure(new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
                    Canvas.SetLeft(words, shape.IsLeft ? shape.X : shape.X - words.DesiredSize.Width / 2);
                    Canvas.SetTop(words, shape.Y - words.DesiredSize.Height / 2);
                    canvas.Children.Add(words);
                    break;
                }
        }
    }

    private static PointCollection Points(IEnumerable<DrawnPoint> points)
    {
        var all = new PointCollection();
        foreach (var point in points) all.Add(new Point(point.X, point.Y));
        return all;
    }

    /// Straight from point to point, or in one curve that bends at them.
    private static PathGeometry Trace(DrawnShape shape)
    {
        var points = shape.Points;
        var figure = new PathFigure { StartPoint = new Point(points[0].X, points[0].Y), IsFilled = false };
        if (!shape.IsSmooth || points.Count < 3)
        {
            figure.Segments.Add(new PolyLineSegment { Points = Points(points.Skip(1)) });
        }
        else
        {
            for (var at = 1; at < points.Count - 1; at++)
            {
                var (bend, next) = (points[at], points[at + 1]);
                var to = at == points.Count - 2 ? next : new DrawnPoint((bend.X + next.X) / 2, (bend.Y + next.Y) / 2);
                figure.Segments.Add(new QuadraticBezierSegment { Point1 = new Point(bend.X, bend.Y), Point2 = new Point(to.X, to.Y) });
            }
        }
        var path = new PathGeometry();
        path.Figures.Add(figure);
        return path;
    }

    private static void Mark(Canvas canvas, DrawnMark mark, DrawnPoint from, DrawnPoint at, Brush ink)
    {
        var length = Math.Sqrt(Math.Pow(at.X - from.X, 2) + Math.Pow(at.Y - from.Y, 2));
        if (mark == DrawnMark.None || length < 0.5) return;
        var (dx, dy) = ((at.X - from.X) / length, (at.Y - from.Y) / length);
        DrawnPoint Step(double back, double side) => new(at.X - dx * back - dy * side, at.Y - dy * back + dx * side);
        switch (mark)
        {
            case DrawnMark.Arrow:
                canvas.Children.Add(new Polygon { Points = Points([at, Step(8, 4), Step(8, -4)]), Fill = ink });
                break;
            case DrawnMark.Circle:
                {
                    var middle = Step(4, 0);
                    var dot = new Ellipse { Width = 7, Height = 7, Fill = ink };
                    Canvas.SetLeft(dot, middle.X - 3.5);
                    Canvas.SetTop(dot, middle.Y - 3.5);
                    canvas.Children.Add(dot);
                    break;
                }
            default:
                foreach (var side in new[] { 4.0, -4.0 })
                {
                    canvas.Children.Add(new Polyline { Points = Points([Step(9, side), Step(1, -side)]), Stroke = ink, StrokeThickness = 1.3 });
                }
                break;
        }
    }
}
