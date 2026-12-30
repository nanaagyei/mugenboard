namespace OpenBoard.Core;

public record HelperChoice(string Kind, string Label, string Notice);
public record PlanRow(bool Selected, string Title, string Notes, uint[] Blocks, string[] References);
public record PlanPreview(string Token, PlanRow[] Rows, string Warning, string Usage = "");

public sealed partial class AppModel
{
    private bool isPlanning;
    /// The planning helpers are open for the selected project.
    public bool IsPlanning
    {
        get => isPlanning;
        set { if (Set(ref isPlanning, value) && value) Opened(Presentation.Planning); }
    }
}
