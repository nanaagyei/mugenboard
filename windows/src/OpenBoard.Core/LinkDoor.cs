using System.IO.Pipes;
using System.Security.Cryptography;
using System.Text;

namespace OpenBoard.Core;

/// Where the open window takes `mugen://` links from a Mugen that was started with one, so an
/// invitation opens in the window that is there. Only this person's programs can reach it, and a link
/// is only ever shown.
public sealed class LinkDoor : IDisposable
{
    /// An invitation is far shorter.
    private const int Longest = 8 * 1024;
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(3);
    /// How many callers find someone at once. Windows takes a call for a pipe that listens by itself, so
    /// one that comes while Mugen is busy, or has another caller, isn't sent away.
    private const int Doors = 4;

    /// Asks for the window itself, when Mugen is started again while it is only in the tray.
    public const string Show = "mugen:show";

    /// Asks only whether this board is open. The door answers, and the window never hears of it.
    public const string IsThere = "mugen:is-there";

    private readonly CancellationTokenSource stop = new();

    /// `opened` is called on another thread.
    public LinkDoor(string storePath, Action<string> opened)
    {
        for (var door = 0; door < Doors; door++) _ = Listen(Name(storePath), opened);
    }

    public static bool IsLink(string text) => text.StartsWith("mugen:", StringComparison.OrdinalIgnoreCase);

    /// One for each store: a test run and the real board don't hear each other.
    internal static string Name(string storePath)
    {
        var path = Path.GetFullPath(storePath);
        if (OperatingSystem.IsWindows()) path = path.ToUpperInvariant();
        return "mugen-links-" + Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(path)))[..24];
    }

    private async Task Listen(string name, Action<string> opened)
    {
        while (!stop.IsCancellationRequested)
        {
            try
            {
                await using var pipe = new NamedPipeServerStream(name, PipeDirection.InOut, Doors, PipeTransmissionMode.Byte,
                    PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
                while (true)
                {
                    await pipe.WaitForConnectionAsync(stop.Token);
                    await Answer(pipe, opened);
                    pipe.Disconnect();
                }
            }
            catch (OperationCanceledException)
            {
                // The window is closing.
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or InvalidOperationException)
            {
                // Another window of the same board listens.
                try { await Task.Delay(TimeSpan.FromSeconds(1), stop.Token); }
                catch (OperationCanceledException) { }
            }
        }
    }

    private async Task Answer(NamedPipeServerStream pipe, Action<string> opened)
    {
        using var patience = CancellationTokenSource.CreateLinkedTokenSource(stop.Token);
        patience.CancelAfter(Patience);
        try
        {
            if (await ReadLine(pipe, patience.Token) is not { } link || !IsLink(link)) return;
            if (link != IsThere) opened(link);
            await pipe.WriteAsync(new byte[] { 1 }, patience.Token);
            // The answer is lost if the pipe closes before it's read. The caller hangs up once it has it.
            _ = await pipe.ReadAsync(new byte[1], patience.Token);
        }
        catch (Exception error) when (error is IOException or OperationCanceledException)
        {
            // Whoever called has gone, or said nothing in time.
        }
    }

    private static async Task<string?> ReadLine(Stream pipe, CancellationToken cancel)
    {
        var line = new MemoryStream();
        var part = new byte[1024];
        while (line.Length <= Longest)
        {
            var count = await pipe.ReadAsync(part, cancel);
            if (count == 0) return null;
            var end = Array.IndexOf(part, (byte)'\n', 0, count);
            line.Write(part, 0, end < 0 ? count : end);
            if (end >= 0) return Encoding.UTF8.GetString(line.ToArray());
        }
        return null;
    }

    /// Hands a link to the window that has this board open. False when there is none.
    /// `wait` is how many milliseconds to look for it.
    public static async Task<bool> Send(string storePath, string link, int wait = 1000)
    {
        if (link.Contains('\n') || Encoding.UTF8.GetByteCount(link) > Longest) return false;
        try
        {
            using var patience = new CancellationTokenSource(Patience);
            await using var pipe = new NamedPipeClientStream(".", Name(storePath), PipeDirection.InOut,
                PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
            // Only a Mugen that was started with a link waits here, and a busy window can take a moment.
            await pipe.ConnectAsync(wait, patience.Token);
            await pipe.WriteAsync(Encoding.UTF8.GetBytes(link + "\n"), patience.Token);
            return await pipe.ReadAsync(new byte[1], patience.Token) == 1;
        }
        catch (Exception error) when (error is TimeoutException or IOException or UnauthorizedAccessException or OperationCanceledException)
        {
            return false;
        }
    }

    public void Dispose() => stop.Cancel();
}
