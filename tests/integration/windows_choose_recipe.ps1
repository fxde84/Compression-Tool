param([int]$AppProcess, [string]$RecipePath)
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class RecipeDialog {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll")]
    static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessage(IntPtr window, uint msg, IntPtr wp, string value);
    [DllImport("user32.dll")]
    static extern bool PostMessage(IntPtr window, uint msg, IntPtr wp, IntPtr lp);

    public static bool Choose(int app, string path) {
        IntPtr dialog = IntPtr.Zero;
        while ((dialog = FindWindowEx(IntPtr.Zero, dialog, "#32770", null)) != IntPtr.Zero) {
            int owner;
            GetWindowThreadProcessId(dialog, out owner);
            if (owner != app) continue;
            // Windows' file dialog assigns cmb13 (1148) to the file name.
            var field = GetDlgItem(dialog, 1148);
            if (field == IntPtr.Zero) continue;
            var combo = FindWindowEx(field, IntPtr.Zero, "ComboBox", null);
            var edit = FindWindowEx(combo != IntPtr.Zero ? combo : field, IntPtr.Zero, "Edit", null);
            var button = GetDlgItem(dialog, 1);
            if (edit == IntPtr.Zero || button == IntPtr.Zero) continue;
            SendMessage(edit, 0x000C, IntPtr.Zero, path); // WM_SETTEXT
            return PostMessage(dialog, 0x0111, new IntPtr(1), button); // WM_COMMAND / IDOK
        }
        return false;
    }
}
"@
$path = (Resolve-Path -LiteralPath $RecipePath).Path
$deadline = [DateTime]::UtcNow.AddSeconds(10)
do {
    if ([RecipeDialog]::Choose($AppProcess, $path)) { return }
    Start-Sleep -Milliseconds 100
} while ([DateTime]::UtcNow -lt $deadline)
throw 'Dateinamensfeld im Rezeptdialog des Testprozesses fehlt.'
