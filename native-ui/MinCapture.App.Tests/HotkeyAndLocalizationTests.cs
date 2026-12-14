using MinCapture.App.Services;
using Xunit;

namespace MinCapture.App.Tests;

public sealed class HotkeyAndLocalizationTests
{
    [Theory]
    [InlineData("Ctrl+Shift+A", Win32Native.MOD_NOREPEAT | Win32Native.MOD_CONTROL | Win32Native.MOD_SHIFT, (uint)'A')]
    [InlineData("CommandOrControl+Shift+O", Win32Native.MOD_NOREPEAT | Win32Native.MOD_CONTROL | Win32Native.MOD_SHIFT, (uint)'O')]
    [InlineData("Alt+F4", Win32Native.MOD_NOREPEAT | Win32Native.MOD_ALT, 0x73u)]
    [InlineData("PrintScreen", Win32Native.MOD_NOREPEAT, 0x2Cu)]
    [InlineData("F12", Win32Native.MOD_NOREPEAT, 0x7Bu)]
    [InlineData("Ctrl+Shift+;", Win32Native.MOD_NOREPEAT | Win32Native.MOD_CONTROL | Win32Native.MOD_SHIFT, 0xBAu)]
    public void TryParseHotkey_AcceptsValidShortcuts(string combo, uint expectedMods, uint expectedVk)
    {
        var ok = Win32Native.TryParseHotkey(combo, out var mods, out var vk);
        Assert.True(ok);
        Assert.Equal(expectedMods, mods);
        Assert.Equal(expectedVk, vk);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("A")]
    [InlineData("1")]
    [InlineData("Space")]
    [InlineData("Ctrl+Shift")]
    [InlineData("Ctrl+NotAKey")]
    [InlineData("Ctrl+A+B")]
    public void TryParseHotkey_RejectsBareTypingKeysAndInvalidStrings(string combo)
    {
        var ok = Win32Native.TryParseHotkey(combo, out _, out _);
        Assert.False(ok);
    }

    [Fact]
    public void LocalizationService_SwitchesBetweenVietnameseAndEnglish()
    {
        var loc = LocalizationService.Instance;
        string? observedLang = null;
        void Handler(string lang) => observedLang = lang;
        loc.LanguageChanged += Handler;
        try
        {
            loc.Language = "en";
            Assert.False(loc.IsVi);
            Assert.Equal("Home", loc.NavHome);
            Assert.Equal("en", observedLang);

            loc.Language = "vi";
            Assert.True(loc.IsVi);
            Assert.Equal("Trang chủ", loc.NavHome);
            Assert.Equal("vi", observedLang);
        }
        finally
        {
            loc.LanguageChanged -= Handler;
        }
    }
}
