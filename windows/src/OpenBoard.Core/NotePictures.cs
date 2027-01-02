namespace OpenBoard.Core;

/// A diagram, table, or image in notes and the lines it stands for, as the core finds them
/// (`core/src/picture.rs`). A line with several images has as many of them.
public sealed record NotePicture
{
    public int FirstLine { get; init; }
    public int LastLine { get; init; }
    /// The line says something else too: the picture goes below it, never in its place.
    public bool KeepsText { get; init; }
    public NotePictureContent Content { get; init; } = new();
}

public enum NotePictureKind { Drawing, Image, WebImage, Problem }

/// Only what belongs to its kind is set.
public sealed record NotePictureContent
{
    public NotePictureKind Kind { get; init; }
    public Drawing? Drawing { get; init; }
    /// A file in the attachments folder.
    public string Name { get; init; } = "";
    public string Url { get; init; } = "";
    public string Alt { get; init; } = "";
    /// How wide its author wants it, when they said so.
    public int? Width { get; init; }
    public string Message { get; init; } = "";
}

/// Shapes in points, from the top left, in the order to draw them.
public sealed record Drawing
{
    public double Width { get; init; }
    public double Height { get; init; }
    public List<DrawnShape> Shapes { get; init; } = new();

    /// What someone who can't see it hears.
    public string Words => string.Join(", ", Shapes.Where(shape => shape.Kind == DrawnKind.Text).Select(shape => shape.Text));
}

public readonly record struct DrawnPoint(double X, double Y);

public enum DrawnKind { Box, Polygon, Line, Text }
public enum DrawnTone { Node, Group, Note, Page, Head }
public enum DrawnStroke { Plain, Dashed, Thick, Faint }
public enum DrawnMark { None, Arrow, Cross, Circle }

/// Only what belongs to its kind is set. A text's `X` is its middle, or its left end when `IsLeft`; its
/// `Y` is its middle.
public sealed record DrawnShape
{
    public DrawnKind Kind { get; init; }
    public double X { get; init; }
    public double Y { get; init; }
    public double Width { get; init; }
    public double Height { get; init; }
    public double Radius { get; init; }
    public DrawnTone Tone { get; init; }
    public List<DrawnPoint> Points { get; init; } = new();
    public DrawnStroke Stroke { get; init; }
    public DrawnMark Start { get; init; }
    public DrawnMark End { get; init; }
    public bool IsSmooth { get; init; }
    public string Text { get; init; } = "";
    public double Size { get; init; }
    public bool IsBold { get; init; }
    public bool IsDim { get; init; }
    public bool IsLeft { get; init; }
}

public enum WebImageKind { Ready, Loading, Failed, Off }

/// How far an image on the web is. Loading: ask again in a moment. Off: turned off in Settings.
public sealed record WebImageState
{
    public WebImageKind Kind { get; init; }
    public string Path { get; init; } = "";
    public string Message { get; init; } = "";
}

public sealed partial class ProjectStore
{
    /// The pictures in notes, by line. A lone carriage return, as the text box has them, ends a line too.
    public List<NotePicture> NotePictures(string notes) =>
        Call<List<NotePicture>>("note_pictures", new { notes = notes.Replace("\r\n", "\n").Replace('\r', '\n') });

    /// Answers at once; the first time it starts loading the image.
    public WebImageState WebImage(string url) => Call<WebImageState>("web_image", new { url });
    public bool WebImagesAllowed() => Call<bool>("web_images_allowed", null);
    public bool AllowWebImages(bool allowed) => Call<bool>("allow_web_images", new { allowed });
}

public sealed partial class AppModel
{
    public bool LoadsWebImages
    {
        get => Attempt(() => Store.WebImagesAllowed());
        set => Attempt(() => { Store.AllowWebImages(value); });
    }
}
