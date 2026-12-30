using OpenBoard.Core;
using Xunit;

namespace OpenBoard.Core.Tests;

public class LoginStartTests
{
    private const string Here = @"C:\Users\Ama\Mugen\Mugen.exe";
    private const string Old = @"C:\Users\Ama\Old Mugen\Mugen.exe";
    private const string Other = @"C:\Program Files\Mugen Player\player.exe";

    private static LoginStart Login(MemoryLoginEntry entry, params string[] files) => new(entry, Here, file => files.Contains(file));

    [Fact]
    public void ItStartsThisMugenInTheBackgroundUntilTurnedOff()
    {
        var entry = new MemoryLoginEntry();
        var login = Login(entry, Here);
        Assert.True(login.TurnOn());
        Assert.Equal($"\"{Here}\" --background", entry.Command);
        Assert.Equal(LoginState.On, login.State);
        Assert.True(login.TurnOff());
        Assert.Null(entry.Command);
        Assert.Equal(LoginState.Off, login.State);
    }

    [Theory]
    [InlineData(null, LoginState.On)]
    [InlineData(new byte[0], LoginState.On)]
    [InlineData(new byte[] { 2, 0, 0, 0 }, LoginState.On)]
    [InlineData(new byte[] { 6, 0, 0, 0 }, LoginState.On)]
    [InlineData(new byte[] { 3, 0, 0, 0, 1, 2 }, LoginState.TurnedOff)]
    [InlineData(new byte[] { 7, 0, 0, 0 }, LoginState.TurnedOff)]
    public void WindowsCanHaveTurnedItOff(byte[]? approval, LoginState expected)
    {
        var entry = new MemoryLoginEntry { Approval = approval };
        var login = Login(entry, Here);
        login.TurnOn();
        Assert.Equal(expected, login.State);
        Assert.Equal(approval, entry.Approval);
    }

    [Theory]
    [InlineData($"\"{Other}\" /tray")]
    [InlineData(@"C:\Tools\sync.exe -quiet")]
    [InlineData(@"""C:\Games\mugen.exe""")]
    [InlineData("something else")]
    public void AnotherProgramsValueStays(string command)
    {
        var entry = new MemoryLoginEntry { Command = command };
        var login = Login(entry, Here, Other);
        Assert.Equal(LoginState.Taken, login.State);
        Assert.False(login.TurnOn());
        Assert.False(login.TurnOff());
        login.Renew();
        Assert.Equal(command, entry.Command);
    }

    [Fact]
    public void AnotherCopyOfMugenGivesWayWhenThePersonAsks()
    {
        var entry = new MemoryLoginEntry { Command = $"\"{Old}\" --background" };
        var login = Login(entry, Here, Old);
        Assert.Equal(LoginState.Off, login.State);
        login.Renew();
        Assert.Contains("Old Mugen", entry.Command);
        Assert.True(login.TurnOff());
        Assert.Contains("Old Mugen", entry.Command);
        Assert.True(login.TurnOn());
        Assert.Equal(LoginState.On, login.State);
    }

    [Fact]
    public void AMugenThatWasMovedStillStarts()
    {
        var entry = new MemoryLoginEntry { Command = $"\"{Old}\" --background" };
        Login(entry, Here).Renew();
        Assert.Equal($"\"{Here}\" --background", entry.Command);

        // Taken away by the person elsewhere, it isn't put back.
        entry.Command = null;
        Login(entry, Here).Renew();
        Assert.Null(entry.Command);
    }

    [Fact]
    public void AComputerThatRefusesSaysNo()
    {
        var login = Login(new MemoryLoginEntry { Refuses = true }, Here);
        Assert.False(login.TurnOn());
        Assert.Equal(LoginState.Off, login.State);
    }

    [Fact]
    public void OnlyWindowsOwnStartIsInTheBackground()
    {
        Assert.True(LoginStart.IsBackground(new[] { "--background" }));
        Assert.False(LoginStart.IsBackground(Array.Empty<string>()));
        Assert.False(LoginStart.IsBackground(new[] { "mugen://join/x" }));
    }
}
