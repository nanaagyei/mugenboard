namespace OpenBoard.Core;

public static class RepositoryPath
{
    /// Whether a path leads into a Linux distribution of WSL, `\\wsl$\Ubuntu\…` or `\\wsl.localhost\…`.
    public static bool IsInWsl(string path)
    {
        var plain = path.Trim().Replace('/', '\\');
        return plain.StartsWith(@"\\wsl$\", StringComparison.OrdinalIgnoreCase)
            || plain.StartsWith(@"\\wsl.localhost\", StringComparison.OrdinalIgnoreCase);
    }
}
