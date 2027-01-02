using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class NotePictureTests
{
    [Fact]
    public void PicturesComeFromTheCoreByLine()
    {
        using var temp = new TempStore();
        var found = temp.Model().Store.NotePictures(
            "See: ![a](https://a.b/x.png)\r<img width=\"40\" src=\"https://a.b/y\">\r\n| a | b |\n|---|---|\n| 1 | 2 |\n\n"
            + "```mermaid\nflowchart LR\n  A -->|go| B\n```\n```mermaid\npie\n```\n![c](attachments/c.png)");
        Assert.Equal(
            [NotePictureKind.WebImage, NotePictureKind.WebImage, NotePictureKind.Drawing, NotePictureKind.Drawing, NotePictureKind.Problem, NotePictureKind.Image],
            found.Select(picture => picture.Content.Kind));
        Assert.Equal([0, 1, 2, 6, 10, 13], found.Select(picture => picture.FirstLine));
        Assert.True(found[0].KeepsText);
        Assert.Equal(("https://a.b/y", 40), (found[1].Content.Url, found[1].Content.Width));
        var flow = found[3].Content.Drawing!;
        Assert.Contains("go", flow.Words);
        Assert.Contains(flow.Shapes, shape => shape is { Kind: DrawnKind.Line, End: DrawnMark.Arrow, Points.Count: > 1 });
        Assert.Contains(flow.Shapes, shape => shape is { Kind: DrawnKind.Box, Tone: DrawnTone.Node, Width: > 0 });
        Assert.NotEmpty(found[4].Content.Message);
        Assert.Equal("c.png", found[5].Content.Name);
    }

    [Fact]
    public void ImagesOnTheWebCanBeTurnedOff()
    {
        using var temp = new TempStore();
        var model = temp.Model();
        Assert.True(model.LoadsWebImages);
        model.LoadsWebImages = false;
        Assert.False(model.LoadsWebImages);
        Assert.Equal(WebImageKind.Off, model.Store.WebImage("https://example.invalid/x.png").Kind);
        Assert.Equal(WebImageKind.Off, model.Store.WebImage("file:///etc/passwd").Kind);
    }
}
