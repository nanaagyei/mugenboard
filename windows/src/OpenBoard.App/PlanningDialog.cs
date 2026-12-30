using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;
using Windows.ApplicationModel.DataTransfer;

namespace OpenBoard.App;

internal static class PlanningDialog
{
    public static ContentDialog Build(AppModel model, Project project)
    {
        var stop = new CancellationTokenSource();
        var panel = new StackPanel { Spacing = 10, Width = 420 }.Id("planning-helpers");
        var dialog = new ContentDialog
        {
            Title = "Planning Helpers",
            CloseButtonText = "Close",
            Content = new ScrollViewer { Content = panel, MaxHeight = 450 },
        };
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var inputs = new StackPanel { Spacing = 8 };
        panel.Children.Add(inputs);
        panel.Children.Add(message);
        dialog.Opened += async (_, _) => await Fill(model, project, dialog, panel, inputs, message, stop.Token);
        dialog.Closed += (_, _) => stop.Cancel();
        return dialog;
    }

    private static async Task Fill(AppModel model, Project project, ContentDialog dialog, StackPanel panel, StackPanel inputs, TextBlock message, CancellationToken stop)
    {
        try
        {
            var helpers = await model.Store.RunAsync<HelperChoice[]>("ai_helpers", new { project = project.Id });
            var provider = (await model.Store.RunAsync<AiProvider[]>("ai_providers")).FirstOrDefault(p => p.Active);
            var choice = new ComboBox { ItemsSource = helpers.Select(h => h.Label).ToArray(), SelectedIndex = 0 }.Id("planning-helper");
            inputs.Children.Add(choice);
            var tasks = model.Tasks.Where(t => t.Status != TaskStatus.Done).ToList();
            var source = new ComboBox
            {
                PlaceholderText = "Choose an open task",
                ItemsSource = tasks.Select(t => $"{model.Identifier(t)} · {t.Title}").ToArray(),
                SelectedIndex = tasks.FindIndex(t => t.Id == model.SelectedTaskId),
                MaxWidth = 410,
            }.Id("planning-task");
            inputs.Children.Add(source);
            var prompt = new TextBox { AcceptsReturn = true, TextWrapping = TextWrapping.Wrap }.Id("planning-prompt");
            inputs.Children.Add(prompt);
            var disclosure = new TextBlock { TextWrapping = TextWrapping.Wrap };
            inputs.Children.Add(disclosure);
            void Refresh()
            {
                var h = helpers[choice.SelectedIndex];
                source.Visibility = h.Kind == "break" ? Visibility.Visible : Visibility.Collapsed;
                prompt.Visibility = h.Kind is "draft" or "ask" ? Visibility.Visible : Visibility.Collapsed;
                prompt.PlaceholderText = h.Kind == "draft" ? "Write a rough line" : "Ask a question";
                disclosure.Text = provider is null ? "Choose a provider in Settings › Agents first." :
                    $"Send {h.Notice} to {provider.Name} ({provider.Model})? Review the answer before using it.";
            }
            choice.SelectionChanged += (_, _) => Refresh();
            Refresh();
            var send = new Button { Content = "Send and Preview", IsEnabled = provider is not null }.Id("planning-send");
            inputs.Children.Add(send);
            send.Click += async (_, _) =>
            {
                if (provider is null) return;
                inputs.Visibility = Visibility.Collapsed;
                message.Text = "Waiting for the provider…";
                try
                {
                    var result = await model.Store.RunAsync<PlanPreview>("ai_plan", new
                    {
                        project = project.Id,
                        provider = provider.Id,
                        kind = helpers[choice.SelectedIndex].Kind,
                        source = source.SelectedIndex < 0 ? "" : tasks[source.SelectedIndex].Id,
                        input = prompt.Text,
                    }, cancel: stop);
                    if (stop.IsCancellationRequested) return;
                    Preview(dialog, model, panel, message, result);
                }
                catch (CoreException e)
                {
                    message.Text = e.UserMessage;
                    inputs.Visibility = Visibility.Visible;
                }
            };
        }
        catch (CoreException e) { message.Text = e.UserMessage; }
    }

    private static void Preview(ContentDialog dialog, AppModel model, StackPanel panel, TextBlock message, PlanPreview preview)
    {
        message.Text = preview.Warning;
        if (preview.Usage.Length > 0) panel.Children.Add(Ui.Caption(preview.Usage).Id("planning-usage"));
        var read = new List<Func<PlanRow>>();
        var form = new StackPanel { Spacing = 8 };
        panel.Children.Add(form);
        foreach (var row in preview.Rows)
        {
            var selected = new CheckBox { Content = $"Include {read.Count + 1}", IsChecked = true }.Id($"planning-include-{read.Count + 1}");
            var title = new TextBox { Text = row.Title }.Id($"planning-title-{read.Count + 1}");
            var notes = new TextBox { Text = row.Notes, TextWrapping = TextWrapping.Wrap, AcceptsReturn = true };
            form.Children.Add(selected);
            form.Children.Add(title);
            form.Children.Add(notes);
            if (row.Blocks.Length > 0) form.Children.Add(Ui.Caption("Blocks " + string.Join(", ", row.Blocks)));
            foreach (var id in row.References)
                form.Children.Add(Ui.Button(id, () =>
                {
                    if (model.Tasks.FirstOrDefault(t => model.Identifier(t) == id) is { } task)
                    {
                        dialog.Hide();
                        model.Open(task);
                    }
                }));
            read.Add(() => row with { Title = title.Text, Notes = notes.Text, Selected = selected.IsChecked == true });
        }
        form.Children.Add(Ui.Button("Copy Selected", () =>
        {
            var data = new DataPackage();
            data.SetText(string.Join("\n\n", read.Select(f => f()).Where(r => r.Selected).Select(r => $"{r.Title}\n{r.Notes}\n{string.Join(", ", r.References)}")));
            Clipboard.SetContent(data);
        }));
        if (preview.Token.Length == 0) return;
        var add = new Button { Content = "Add Selected" }.Id("planning-add");
        form.Children.Add(add);
        add.Click += async (_, _) =>
        {
            add.IsEnabled = false;
            try
            {
                var token = await model.Store.RunAsync<string>("ai_plan_add", new { preview.Token, rows = read.Select(f => f()).ToArray() });
                model.ReloadTasks();
                form.Visibility = Visibility.Collapsed;
                message.Text = "Added to To Do.";
                panel.Children.Add(Ui.Button("Undo", async () =>
                {
                    try
                    {
                        await model.Store.RunAsync<bool>("ai_plan_undo", new { token });
                        model.ReloadTasks();
                        dialog.Hide();
                    }
                    catch (CoreException e) { message.Text = e.UserMessage; }
                }).Id("planning-undo"));
            }
            catch (CoreException e) { message.Text = e.UserMessage; message.StartBringIntoView(); add.IsEnabled = true; }
        };
    }
}
