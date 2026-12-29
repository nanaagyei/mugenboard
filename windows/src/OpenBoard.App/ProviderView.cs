using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenBoard.Core;

namespace OpenBoard.App;

internal sealed class ProviderView : StackPanel
{
    private readonly ProjectStore store;
    private readonly StackPanel saved = new() { Spacing = 6 };
    private readonly ComboBox choice = new() { ItemsSource = new[] { "Anthropic", "OpenAI", "Google", "OpenRouter", "Custom" }, SelectedIndex = 0 };
    private readonly TextBox address = new() { PlaceholderText = "OpenAI-compatible API base URL, including /v1", Visibility = Visibility.Collapsed };
    private readonly PasswordBox key = new() { PlaceholderText = "API key (optional on local servers)" };
    private readonly ComboBox models = new() { PlaceholderText = "Choose a model", MaxWidth = 390 };
    private readonly TextBlock status = new() { TextWrapping = TextWrapping.Wrap };
    private readonly Button add = new() { Content = "Save and Use", IsEnabled = false };

    public ProviderView(ProjectStore store)
    {
        this.store = store;
        Spacing = 8;
        Children.Add(saved);
        Children.Add(choice);
        Children.Add(address);
        Children.Add(new TextBlock { Text = "HTTP is unencrypted. Only use it on a trusted private network or this computer.", TextWrapping = TextWrapping.Wrap });
        Children.Add(key);
        Children.Add(Ui.Button("Test", () => _ = Run(TestAsync)).Id("provider-test"));
        Children.Add(models);
        Children.Add(add);
        Children.Add(status);
        choice.SelectionChanged += (_, _) =>
        {
            address.Visibility = choice.SelectedIndex == 4 ? Visibility.Visible : Visibility.Collapsed;
            ClearKey();
        };
        address.TextChanged += (_, _) => ClearKey();
        key.PasswordChanged += (_, _) => ResetModels();
        models.SelectionChanged += (_, _) => add.IsEnabled = models.SelectedItem is string;
        add.Click += (_, _) => _ = Run(SaveAsync);
        _ = Run(RefreshAsync);
    }

    private string Destination => choice.SelectedIndex == 4 ? address.Text : (string)choice.SelectedItem;

    private void ClearKey()
    {
        key.Password = "";
        ResetModels();
    }

    private void ResetModels()
    {
        models.ItemsSource = null;
        add.IsEnabled = false;
        status.Text = "";
    }

    private async Task Run(Func<Task> action)
    {
        IsHitTestVisible = false;
        foreach (var element in Children.OfType<Control>()) element.IsEnabled = false;
        status.Text = "Checking…";
        try
        {
            await action();
            status.Text = "";
        }
        catch (CoreException error) { status.Text = error.Message; }
        finally
        {
            IsHitTestVisible = true;
            foreach (var element in Children.OfType<Control>()) element.IsEnabled = true;
            add.IsEnabled = models.SelectedItem is string;
        }
    }

    private async Task TestAsync()
    {
        models.ItemsSource = null;
        models.ItemsSource = await store.RunAsync<string[]>("ai_test", new { name = Destination, key = key.Password });
        models.SelectedIndex = 0;
    }

    private async Task SaveAsync()
    {
        await store.RunAsync<AiProvider>("ai_add", new { name = Destination, key = key.Password, model = (string)models.SelectedItem });
        ClearKey();
        await RefreshAsync();
    }

    private async Task SelectAsync(string id, bool remove)
    {
        await store.RunAsync<bool>("ai_select", new { id, remove });
        await RefreshAsync();
    }

    private async Task RefreshAsync()
    {
        var rows = await store.RunAsync<AiProvider[]>("ai_providers");
        saved.Children.Clear();
        foreach (var row in rows)
        {
            saved.Children.Add(new TextBlock { Text = $"{(row.Active ? "✓ " : "")}{row.Name} · {row.Model}", TextWrapping = TextWrapping.Wrap });
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            if (!row.Active) buttons.Children.Add(Ui.Button("Use", () => _ = Run(() => SelectAsync(row.Id, false))));
            buttons.Children.Add(Ui.Button("Remove", () => _ = Run(() => SelectAsync(row.Id, true))));
            saved.Children.Add(buttons);
        }
    }
}
