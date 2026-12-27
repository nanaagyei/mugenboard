using OpenBoard.Core;

namespace OpenBoard.Core.Tests;

public sealed class TempStore : IDisposable
{
    public string Folder { get; } = System.IO.Path.Combine(System.IO.Path.GetTempPath(), "openboard-tests-" + Guid.NewGuid().ToString("N"));
    public string Path => System.IO.Path.Combine(Folder, "Mugen.sqlite");
    public ProjectStore Store { get; }

    public TempStore(bool seeded = false)
    {
        Directory.CreateDirectory(Folder);
        Store = ProjectStore.Open(Path);
        if (seeded) SeedData.FillIfEmpty(Store);
    }

    public AppModel Model(AppSettings? settings = null) => new(Store, Path, settings ?? AppSettings.InMemory());

    public void Dispose()
    {
        Store.Dispose();
        // Git keeps its objects read-only, and Windows doesn't delete such files.
        foreach (var file in new DirectoryInfo(Folder).EnumerateFiles("*", SearchOption.AllDirectories))
            if (file.IsReadOnly) file.IsReadOnly = false;
        try { Directory.Delete(Folder, recursive: true); }
        catch (IOException) { }
    }
}
