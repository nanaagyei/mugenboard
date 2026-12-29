namespace OpenBoard.Core;

public sealed record AiProvider(string Id, string Name, string Model, bool Keyed, bool Active);
