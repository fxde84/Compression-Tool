param([int]$AppProcess, [switch]$Cancel, [Parameter(ValueFromRemainingArguments=$true)][string[]]$Paths)
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class FileDialog {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll")]
    static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    delegate bool ChildCallback(IntPtr child, IntPtr data);
    [DllImport("user32.dll")]
    static extern bool EnumChildWindows(IntPtr parent, ChildCallback callback, IntPtr data);
    [DllImport("user32.dll")]
    static extern int GetDlgCtrlID(IntPtr child);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassName(IntPtr child, StringBuilder name, int count);
    [DllImport("user32.dll")]
    static extern IntPtr GetParent(IntPtr child);
    [DllImport("user32.dll")]
    static extern bool IsWindowVisible(IntPtr child);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessage(IntPtr window, uint msg, IntPtr wp, string value);
    [DllImport("user32.dll")]
    static extern bool PostMessage(IntPtr window, uint msg, IntPtr wp, IntPtr lp);

    static string ClassName(IntPtr window) {
        var buffer = new StringBuilder(80);
        GetClassName(window, buffer, buffer.Capacity);
        return buffer.ToString();
    }

    static IntPtr Descendant(IntPtr dialog, int id, string cls, string parentClass = null) {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(dialog, delegate(IntPtr child, IntPtr unused) {
            if (GetDlgCtrlID(child) != id || !IsWindowVisible(child) || ClassName(child) != cls) return true;
            if (parentClass != null && ClassName(GetParent(child)) != parentClass) return true;
            found = child;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static bool Choose(int app, string path, bool cancel) {
        IntPtr dialog = IntPtr.Zero;
        while ((dialog = FindWindowEx(IntPtr.Zero, dialog, "#32770", null)) != IntPtr.Zero) {
            int owner;
            GetWindowThreadProcessId(dialog, out owner);
            if (owner != app) continue;
            int command = cancel ? 2 : 1; // IDCANCEL / IDOK
            var button = GetDlgItem(dialog, command);
            if (button == IntPtr.Zero) button = Descendant(dialog, command, "Button");
            if (button == IntPtr.Zero) continue;
            if (!cancel) {
                var edit = IntPtr.Zero;
                var field = GetDlgItem(dialog, 1148); // cmb13 in the classic Open dialog
                if (field != IntPtr.Zero) {
                    var combo = FindWindowEx(field, IntPtr.Zero, "ComboBox", null);
                    edit = FindWindowEx(combo != IntPtr.Zero ? combo : field, IntPtr.Zero, "Edit", null);
                }
                // IFileSaveDialog nests its file-name Edit in a DirectUI combo.
                if (edit == IntPtr.Zero) edit = Descendant(dialog, 1001, "Edit", "ComboBox");
                if (edit == IntPtr.Zero) continue;
                SendMessage(edit, 0x000C, IntPtr.Zero, path); // WM_SETTEXT
            }
            if (GetParent(button) == dialog)
                return PostMessage(dialog, 0x0111, new IntPtr(command), button); // WM_COMMAND
            return PostMessage(button, 0x00F5, IntPtr.Zero, IntPtr.Zero); // BM_CLICK, via the actual parent
        }
        return false;
    }
}
"@
$resolved = @(foreach ($path in $Paths) {
    # Save dialogs receive a new filename; its parent directory already exists.
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($path)
})
$value = if ($Cancel) { '' } elseif ($resolved.Count -eq 1) { $resolved[0] } else { '"' + ($resolved -join '" "') + '"' }
$deadline = [DateTime]::UtcNow.AddSeconds(20)
do {
    if ([FileDialog]::Choose($AppProcess, $value, $Cancel.IsPresent)) { return }
    Start-Sleep -Milliseconds 100
} while ([DateTime]::UtcNow -lt $deadline)
throw 'Dateinamensfeld im Dateidialog des Testprozesses fehlt.'
