param([int]$AppProcess, [switch]$Save, [switch]$Cancel, [switch]$English, [Parameter(ValueFromRemainingArguments=$true)][string[]]$Paths)
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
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
    [DllImport("user32.dll")]
    static extern bool IsWindowEnabled(IntPtr child);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessage(IntPtr window, uint msg, IntPtr wp, string value);
    [DllImport("user32.dll", EntryPoint = "SendMessageW")]
    static extern IntPtr SendNumber(IntPtr window, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll", EntryPoint = "SendMessageW", CharSet = CharSet.Unicode)]
    static extern IntPtr SendBuffer(IntPtr window, uint msg, IntPtr wp, StringBuilder value);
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

    static string ReadText(IntPtr control) {
        int length = SendNumber(control, 0x000E, IntPtr.Zero, IntPtr.Zero).ToInt32(); // WM_GETTEXTLENGTH
        var buffer = new StringBuilder(length + 1);
        SendBuffer(control, 0x000D, new IntPtr(buffer.Capacity), buffer); // WM_GETTEXT
        return buffer.ToString();
    }

    public static string LastStatus = "";

    static bool SetSaveName(IntPtr dialog, string path, string suggestedName) {
        var matches = new List<IntPtr>();
        var observed = new List<string>();
        EnumChildWindows(dialog, delegate(IntPtr child, IntPtr unused) {
            if (!IsWindowVisible(child) || !IsWindowEnabled(child) || ClassName(child) != "Edit" ||
                ClassName(GetParent(child)) != "ComboBox" || GetDlgCtrlID(child) == 41477) return true;
            string value = ReadText(child);
            observed.Add(GetDlgCtrlID(child) + "=[" + value + "]");
            if (value == suggestedName + ".json" || value == suggestedName) matches.Add(child);
            return true;
        }, IntPtr.Zero);
        LastStatus = "Visible combo edits in Save dialog: " + String.Join(", ", observed);
        if (matches.Count == 0) return false; // The native dialog may still be populating the filename.
        if (matches.Count != 1) throw new InvalidOperationException("Ambiguous suggested filename. " + LastStatus);
        IntPtr edit = matches[0], combo = GetParent(edit);
        SendNumber(edit, 0x00B1, IntPtr.Zero, new IntPtr(-1)); // EM_SETSEL: select the complete suggestion
        SendMessage(edit, 0x00C2, new IntPtr(1), path); // EM_REPLACESEL, not a window caption change
        // Shell dialogs can cache the combo's selected name. Notify its real owner
        // through CBN_EDITCHANGE, as when a user types in the embedded Edit.
        int change = (5 << 16) | (GetDlgCtrlID(combo) & 0xFFFF);
        SendNumber(GetParent(combo), 0x0111, new IntPtr(change), combo); // WM_COMMAND
        for (int i = 0; i < 2; ++i) {
            Thread.Sleep(125);
            string fieldName = ReadText(edit), comboName = ReadText(combo);
            if (fieldName != path || comboName != path)
                throw new InvalidOperationException("Filename not synchronized; Save was not clicked. Edit=[" +
                    fieldName + "], combo=[" + comboName + "], expected=[" + path + "]");
        }
        return true;
    }

    public static bool Choose(int app, string path, bool save, bool cancel, bool english) {
        IntPtr dialog = IntPtr.Zero;
        while ((dialog = FindWindowEx(IntPtr.Zero, dialog, "#32770", null)) != IntPtr.Zero) {
            int owner;
            GetWindowThreadProcessId(dialog, out owner);
            if (owner != app || !IsWindowVisible(dialog)) continue;
            if (save && ReadText(dialog) != (english ? "Save recipe" : "Rezept speichern")) continue;
            int command = cancel ? 2 : 1; // IDCANCEL / IDOK
            var button = GetDlgItem(dialog, command);
            if (button == IntPtr.Zero || ClassName(button) != "Button" || !IsWindowVisible(button))
                button = Descendant(dialog, command, "Button");
            if (button == IntPtr.Zero || !IsWindowEnabled(button)) continue;
            if (save && !cancel) {
                if (!SetSaveName(dialog, path, english ? "Recipe" : "Rezept")) continue;
            } else if (!cancel) {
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
            if (!save && GetParent(button) == dialog)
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
    if ([FileDialog]::Choose($AppProcess, $value, $Save.IsPresent, $Cancel.IsPresent, $English.IsPresent)) { return }
    Start-Sleep -Milliseconds 100
} while ([DateTime]::UtcNow -lt $deadline)
throw ('Dateinamensfeld im Dateidialog des Testprozesses fehlt. ' + [FileDialog]::LastStatus)
