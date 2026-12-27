using System.Globalization;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace OpenBoard.Core;

/// One setting a connector's manifest asks for.
public sealed record ConnectorField
{
    public string Key { get; init; } = "";
    public string Label { get; init; } = "";
    /// text, secret, url, number, toggle, choice, list, folder, file, duration, project, lane, label,
    /// module, or mapping.
    public string Kind { get; init; } = "";
    public string Help { get; init; } = "";
    public string Placeholder { get; init; } = "";
    public string? DefaultJson { get; init; }
    public bool Required { get; init; }
    public List<string> Options { get; init; } = new();
    public string OptionsFrom { get; init; } = "";

    /// What a field holds as the JSON its kind takes: a boolean, a number, a list, or text. The core
    /// checks it; text that isn't a number goes as it is, so its answer says what's wrong.
    public static string Json(string kind, string text) => kind switch
    {
        "mapping" => text,
        "toggle" => text == "true" ? "true" : "false",
        "number" when double.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture, out var number)
            && double.IsFinite(number) => JsonSerializer.Serialize(number),
        "list" => JsonSerializer.Serialize(Lines(text)),
        "secret" => JsonSerializer.Serialize(text),
        _ => JsonSerializer.Serialize(text.Trim()),
    };

    /// The same, or nothing when the field was emptied, which clears the setting.
    public string? Typed(string text) => Kind switch
    {
        "secret" => text.Length == 0 ? null : Json(Kind, text),
        "list" => Lines(text).Count == 0 ? null : Json(Kind, text),
        _ => string.IsNullOrWhiteSpace(text) ? null : Json(Kind, text),
    };

    /// The saved value, or the default, as the text its control shows: a list one per line.
    public string Shown(ConnectorValue? value)
    {
        if ((value?.ValueJson ?? DefaultJson) is not { } json) return "";
        try
        {
            using var parsed = JsonDocument.Parse(json);
            var root = parsed.RootElement;
            return root.ValueKind switch
            {
                JsonValueKind.Array => string.Join("\n", root.EnumerateArray().Select(item => item.ToString())),
                JsonValueKind.True => "true",
                JsonValueKind.False => "false",
                JsonValueKind.Null => "",
                // The core keeps 10 as 10.0; people typed 10.
                JsonValueKind.Number => root.GetDouble().ToString(CultureInfo.InvariantCulture),
                _ => root.ToString(),
            };
        }
        catch (JsonException) { return ""; }
    }

    /// The saved pairs of a mapping, by name.
    public SortedDictionary<string, string> Mapping(ConnectorValue? value)
    {
        var pairs = new SortedDictionary<string, string>(StringComparer.Ordinal);
        if ((value?.ValueJson ?? DefaultJson) is not { } json) return pairs;
        try
        {
            using var parsed = JsonDocument.Parse(json);
            if (parsed.RootElement.ValueKind == JsonValueKind.Object)
                foreach (var pair in parsed.RootElement.EnumerateObject()) pairs[pair.Name] = pair.Value.ToString();
        }
        catch (JsonException) { }
        return pairs;
    }

    private static List<string> Lines(string text) =>
        text.Split('\n', '\r').Select(line => line.Trim()).Where(line => line.Length > 0).ToList();
}

public sealed record ConnectorValue
{
    public string Key { get; init; } = "";
    /// The saved value as JSON, or none; never a secret's value.
    public string? ValueJson { get; init; }
    public bool SecretSaved { get; init; }
}

public sealed record ConnectorAction
{
    public string Id { get; init; } = "";
    public string Label { get; init; } = "";
    /// "", "file", or "folder".
    public string Input { get; init; } = "";
}

public sealed record ConnectorChoice
{
    public string Action { get; init; } = "";
    public string Label { get; init; } = "";
    public bool Destructive { get; init; }
}

/// What a run asked the person; each choice runs one of its actions.
public sealed record ConnectorQuestion
{
    public string Title { get; init; } = "";
    public string Message { get; init; } = "";
    public List<ConnectorChoice> Choices { get; init; } = new();
}

public sealed record ConnectorPermission
{
    public string Name { get; init; } = "";
    public string Means { get; init; } = "";
    public bool IsNew { get; init; }
}

public sealed record ConnectorRun
{
    public long EndedAt { get; init; }
    public string Status { get; init; } = "";
    public string Error { get; init; } = "";
    public string Setting { get; init; } = "";
}

/// An installed connector, as the core's hub gives it.
public sealed record ConnectorInfo
{
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    public string Version { get; init; } = "";
    public string Homepage { get; init; } = "";
    /// schedule, always, on-change, or manual.
    public string Mode { get; init; } = "";
    public string Every { get; init; } = "";
    public string Fastest { get; init; } = "";
    public ulong FastestSeconds { get; init; }
    public long? NextRun { get; init; }
    public bool Enabled { get; init; }
    public List<ConnectorPermission> Permissions { get; init; } = new();
    public bool Check { get; init; }
    public bool OnRemove { get; init; }
    public List<ConnectorField> Settings { get; init; } = new();
    public List<ConnectorField> ProjectSettings { get; init; } = new();
    public List<ConnectorValue> Values { get; init; } = new();
    public List<ConnectorAction> Actions { get; init; } = new();
    /// Labels of the required settings that are still empty.
    public List<string> Missing { get; init; } = new();
    public List<string> Projects { get; init; } = new();
    public ConnectorRun? LastRun { get; init; }
    public bool Running { get; init; }
    public string LiveStatus { get; init; } = "";
    public double? Progress { get; init; }
    public string Attention { get; init; } = "";
    public ConnectorQuestion? Question { get; init; }
    public string Folder { get; init; } = "";

    [JsonIgnore]
    public bool IsOn => Enabled || Projects.Count > 0;

    /// What stands under the name: running now, why it needs a look, or how the last run went.
    [JsonIgnore]
    public string Summary
    {
        get
        {
            if (Running) return LiveStatus.Length == 0 ? "Running…" : LiveStatus;
            if (Attention.Length > 0) return Attention;
            if (LastRun is not { } run) return IsOn ? "Not run yet" : "Off";
            var when = Day.Relative(run.EndedAt);
            return run.Status.Length == 0 ? $"Ran {(when == "now" ? "just now" : when)}" : $"{run.Status} · {when}";
        }
    }

    /// Its homepage when it's a web address; a manifest can say anything, so nothing else opens.
    [JsonIgnore]
    public Uri? Website => Uri.TryCreate(Homepage, UriKind.Absolute, out var uri)
        && (uri.Scheme == Uri.UriSchemeHttps || uri.Scheme == Uri.UriSchemeHttp) ? uri : null;

    public ConnectorValue? Value(string key) => Values.Find(value => value.Key == key);

    private static readonly (string Every, ulong Seconds, string Title)[] AllPaces =
    {
        ("1m", 60, "Every minute"), ("5m", 300, "Every 5 minutes"), ("15m", 900, "Every 15 minutes"),
        ("30m", 1800, "Every 30 minutes"), ("1h", 3600, "Every hour"), ("6h", 21_600, "Every 6 hours"),
        ("1d", 86_400, "Every day"),
    };

    /// The paces to offer: none faster than its manifest allows.
    public List<(string Every, string Title)> Paces()
    {
        var paces = AllPaces.Where(pace => pace.Seconds >= FastestSeconds).Select(pace => (pace.Every, pace.Title)).ToList();
        if (Fastest.Length > 0 && !paces.Exists(pace => pace.Every == Fastest))
            paces.Insert(0, (Fastest, $"As often as it allows ({Fastest})"));
        return paces;
    }
}

public sealed record ConnectorProjectInfo
{
    public bool Enabled { get; init; }
    public List<ConnectorValue> Values { get; init; } = new();
}

/// What adding a folder would do, to show before asking.
public sealed record ConnectorProposal
{
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    public string Version { get; init; } = "";
    public string Author { get; init; } = "";
    public string? InstalledVersion { get; init; }
    public List<ConnectorPermission> Permissions { get; init; } = new();

    [JsonIgnore]
    public string Byline =>
        (InstalledVersion is { } installed ? $"Version {installed} → {Version}" : $"Version {Version}")
        + (Author.Length == 0 ? "" : $" by {Author}");

    public bool Same(ConnectorProposal other) => OpenBoard.Core.Json.Same(this, other);
}

/// What Validate or an action answered.
public sealed record ConnectorAnswer
{
    public bool Ok { get; init; }
    public string Message { get; init; } = "";
    /// The setting the answer points at, if any.
    public string Setting { get; init; } = "";
}

public sealed record ConnectorOption
{
    public string Value { get; init; } = "";
    public string Label { get; init; } = "";
}

/// The connectors of this computer: adding and removing them, their settings, and running them. The
/// rules live in the core; what can take a while (a connector's program) goes through a job there, so
/// the window never waits.
public sealed class ConnectorsModel
{
    /// The work asked for here that is still going on for one connector.
    private sealed record Work(string Name, CancellationTokenSource Cancel);

    public const string Validating = "check";

    private readonly ProjectStore store;
    private readonly Action<string> showError;
    private readonly Dictionary<string, Work> working = new(StringComparer.Ordinal);
    private readonly Dictionary<string, ConnectorAnswer> answers = new(StringComparer.Ordinal);
    private readonly HashSet<string> putOff = new(StringComparer.Ordinal);
    private ulong? generation;

    public ConnectorsModel(ProjectStore store, Action<string> showError)
    {
        this.store = store;
        this.showError = showError;
    }

    public IReadOnlyList<ConnectorInfo> All { get; private set; } = Array.Empty<ConnectorInfo>();

    /// False when `mugen connector serve` runs them; the app then only shows and configures them.
    public bool RunsHere { get; private set; }

    public bool NeedsAttention => All.Any(connector => connector.Attention.Length > 0);

    /// Something about the connectors changed: their settings, a run, or work asked for here.
    public event Action? Changed;

    public ConnectorInfo? Find(string id) => All.FirstOrDefault(connector => connector.Id == id);

    /// The name of the work going on for it (`Validating`, "reset", "remove", or an action's id).
    public string? WorkingOn(string id) => working.GetValueOrDefault(id)?.Name;

    public ConnectorAnswer? Answer(string id) => answers.GetValueOrDefault(id);

    public void Dismiss(string id) => answers.Remove(id);

    /// Starts running them by their mode while the app is open.
    public void Start()
    {
        Try(() => RunsHere = store.Hub<bool>("start"));
        Reload();
    }

    /// Stops every run and every call going on; the app calls it when it closes.
    public void Stop()
    {
        RunsHere = false;
        store.Hub<bool>("stop");
    }

    /// Reads them again when something changed. The window calls it once a second.
    public void Poll()
    {
        try
        {
            if (store.Hub<ulong>("generation") == generation) return;
        }
        catch (CoreException) { return; }
        Reload();
    }

    public void Reload()
    {
        try
        {
            // Kept first, so a list that can't be read is an error once, not every second.
            generation = store.Hub<ulong>("generation");
            All = store.Hub<List<ConnectorInfo>>("list");
        }
        catch (CoreException error) { showError(error.UserMessage); }
        Changed?.Invoke();
    }

    public ConnectorProposal? Inspect(string folder) =>
        Try(() => store.Hub<ConnectorProposal>("inspect", new { folder }));

    /// Adds or updates the connector in `folder`, if it's still what the person agreed to.
    public ConnectorInfo? Add(string folder, ConnectorProposal agreed)
    {
        var added = Try(() =>
        {
            if (!store.Hub<ConnectorProposal>("inspect", new { folder }).Same(agreed))
                throw new CoreException(CoreErrorKind.InvalidInput, "The connector changed since you looked. Add it again.");
            return store.Hub<ConnectorInfo>("add", new { folder });
        });
        Reload();
        return added;
    }

    /// Saves a setting at once; nothing clears it. Answers why it was refused, to show under it.
    public string? Set(string id, string key, string? valueJson, string? projectId = null) =>
        Refusal(() => store.Hub<bool>("set", new { id, key, value_json = valueJson, project_id = projectId }));

    public string? SetEnabled(string id, bool enabled, string? projectId = null) =>
        Refusal(() => store.Hub<bool>("enable", new { id, enabled, project_id = projectId }));

    /// A pace such as "15m" or a cron line; nothing goes back to its own.
    public string? SetEvery(string id, string? every) => Refusal(() => store.Hub<bool>("every", new { id, every }));

    public ConnectorProjectInfo ForProject(string id, string projectId)
    {
        try { return store.Hub<ConnectorProjectInfo>("project", new { id, project_id = projectId }); }
        catch (CoreException) { return new ConnectorProjectInfo(); }
    }

    public void Run(string id)
    {
        Try(() => store.Hub<bool>("run", new { id }));
        Reload();
    }

    /// Stops its run, or what was asked of it here.
    public void StopRun(string id)
    {
        if (working.TryGetValue(id, out var work)) work.Cancel.Cancel();
        Try(() => store.Hub<bool>("cancel", new { id }));
        Reload();
    }

    /// Runs every connector that's on and ready, now.
    public void RunAll()
    {
        Reload();
        foreach (var connector in All.Where(one => one.IsOn && one.Missing.Count == 0 && !one.Running))
            if (Refused(() => store.Hub<bool>("run", new { id = connector.Id })) is { } refused)
            {
                showError(refused);
                break;
            }
        Reload();
    }

    public string Log(string id) => Try(() => store.Hub<string>("log", new { id })) ?? "";

    /// Validate: asks the connector whether its settings work.
    public Task Check(string id) => Ask(id, Validating, "hub_check", new { id });

    public Task RunAction(string id, string action, string? input = null) =>
        Ask(id, action, "hub_action", new { id, action, input });

    /// Runs the action behind a choice; only a failure is worth a message.
    public async Task Choose(string id, ConnectorChoice choice)
    {
        await RunAction(id, choice.Action);
        if (answers.TryGetValue(id, out var answer) && answer.Ok) answers.Remove(id);
        Changed?.Invoke();
    }

    public Task Reset(string id) => TidyUp(id, "reset", "was reset");

    public Task Remove(string id) => TidyUp(id, "remove", "was removed");

    /// The choices of a menu that asks the connector for them.
    public Task<List<ConnectorOption>> Options(string id, string name, CancellationToken cancel = default) =>
        store.RunAsync<List<ConnectorOption>>("hub_options", new { id, name }, cancel: cancel);

    /// The connector whose question should show over the window: the first that wasn't put off.
    public ConnectorInfo? Asking => All.FirstOrDefault(connector =>
        connector is { Question: not null, Running: false } && !putOff.Contains(QuestionKey(connector)));

    /// Decide Later: it stays on the connector's row, and shows over the window again when it changes.
    public void PutOff(ConnectorInfo connector) => putOff.Add(QuestionKey(connector));

    private static string QuestionKey(ConnectorInfo connector) =>
        string.Join('\n', connector.Id, connector.Question?.Title, connector.Question?.Message);

    private async Task Ask(string id, string name, string method, object args)
    {
        if (Begin(id, name) is not { } work) return;
        try { answers[id] = await store.RunAsync<ConnectorAnswer>(method, args, cancel: work.Cancel.Token); }
        catch (CoreException error) { answers[id] = new ConnectorAnswer { Message = error.UserMessage }; }
        finally { End(id); }
    }

    /// Reset and remove: a connector may tidy up outside first, for up to 30 seconds.
    private async Task TidyUp(string id, string method, string done)
    {
        var name = Find(id)?.Name ?? id;
        if (Begin(id, method) is null) return;
        try
        {
            var untidy = await store.RunAsync<string>("hub_" + method, new { id });
            if (untidy.Length > 0) showError($"{name} {done}, but it couldn't tidy up outside Mugen: {untidy}");
        }
        catch (CoreException error) { showError(error.UserMessage); }
        finally { End(id); }
    }

    private Work? Begin(string id, string name)
    {
        if (working.ContainsKey(id)) return null;
        answers.Remove(id);
        var work = working[id] = new Work(name, new CancellationTokenSource());
        Changed?.Invoke();
        return work;
    }

    private void End(string id)
    {
        if (working.Remove(id, out var work)) work.Cancel.Dispose();
        Reload();
    }

    private string? Refusal(Action change)
    {
        var refused = Refused(change);
        Reload();
        return refused;
    }

    private static string? Refused(Action change)
    {
        try
        {
            change();
            return null;
        }
        catch (CoreException error) { return error.UserMessage; }
    }

    private T? Try<T>(Func<T> call)
    {
        try { return call(); }
        catch (CoreException error)
        {
            showError(error.UserMessage);
            return default;
        }
    }
}
