param([int]$AppProcess, [Parameter(ValueFromRemainingArguments=$true)][string[]]$Paths)
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.Collections.Specialized;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;
using System.Threading;

// A real OLE file-list source, used only by the Windows acceptance test.
// Release the drop only over our test window, never over another application.
public static class TestFileDrop {
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr hwnd, int cmd);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder name, int max);
    static string Class(IntPtr hwnd) { var s = new System.Text.StringBuilder(100); GetClassName(hwnd,s,100); return s.ToString(); }
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flag);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] static extern bool PostThreadMessage(uint thread, uint msg, IntPtr wp, IntPtr lp);
    public static void Run(IntPtr window, string[] paths) {
        Application.OleRequired();
        SetProcessDPIAware();
        if (window == IntPtr.Zero) throw new Exception("Testfenster fehlt.");
        ShowWindow(window, 9);
        // An owned or always-on-top window may cover one part of the client area.
        // Pick a visible point in this process before positioning the cursor.
        var point = Point.Empty;
        for (int attempt = 0; attempt < 30 && point.IsEmpty; ++attempt) {
            SetForegroundWindow(window);
            SetWindowPos(window, new IntPtr(-2), 0,0,0,0,3);
            SetWindowPos(window, new IntPtr(-1), 0,0,0,0,3);
            foreach (int y in new[] {180, 280, 100, 360})
                foreach (int x in new[] {140, 320, 500, 60}) {
                    var candidate = new Point(x, y);
                    ClientToScreen(window, ref candidate);
                    if (GetAncestor(WindowFromPoint(candidate), 2) == window) point = candidate;
                }
            if (point.IsEmpty) Thread.Sleep(100);
        }
        if (point.IsEmpty) {
            SetWindowPos(window, new IntPtr(-2), 0,0,0,0,3);
            throw new Exception("Das Windows-Testfenster ist verdeckt.");
        }
        Point saved = Cursor.Position;
        var files = new StringCollection();
        files.AddRange(paths);
        var data = new DataObject();
        data.SetFileDropList(files);
        try {
            Cursor.Position = point;
            using (var source = new Control())
            using (var finished = new ManualResetEvent(false))
            {
                var handle = source.Handle;
                IntPtr startRoot = GetAncestor(WindowFromPoint(point),2);
                var time = Stopwatch.StartNew();
                int feedback = 0, queries = 0;
                source.GiveFeedback += delegate { feedback++; };
                source.QueryContinueDrag += delegate(object sender, QueryContinueDragEventArgs e) {
                    queries++;
                    if (time.ElapsedMilliseconds > 4000 || e.EscapePressed)
                        e.Action = DragAction.Cancel;
                    else if (time.ElapsedMilliseconds > 500 &&
                             GetAncestor(WindowFromPoint(Cursor.Position), 2) == window)
                        e.Action = DragAction.Drop;
                    else e.Action = DragAction.Continue;
                };
                uint thread = GetCurrentThreadId();
                var wake = new Thread(() => {
                    for (int i = 0; i < 90 && !finished.WaitOne(50); ++i) {
                        Cursor.Position = new Point(point.X + i % 2, point.Y);
                        var location = new IntPtr((point.Y << 16) | (point.X + i % 2 & 0xffff));
                        PostThreadMessage(thread, 0x0200, IntPtr.Zero, location);
                        if (i >= 10) PostThreadMessage(thread, 0x0202, IntPtr.Zero, location);
                    }
                });
                wake.IsBackground = true;
                wake.Start();
                var effect = source.DoDragDrop(data, DragDropEffects.Copy);
                finished.Set();
                wake.Join();
                if (effect != DragDropEffects.Copy)
                    throw new Exception("OLE-Dateiliste nicht angenommen. Testfenster: " + window +
                        ", Fenster am Zielpunkt: " + GetAncestor(WindowFromPoint(Cursor.Position), 2) +
                        ", Soll/Ist: " + point + "/" + Cursor.Position +
                        ", Treffer am Sollpunkt: " + GetAncestor(WindowFromPoint(point), 2) +
                        " (" + Class(GetAncestor(WindowFromPoint(point), 2)) + "), Startfenster " + startRoot +
                        ", Dauer: " + time.ElapsedMilliseconds + ", Rueckmeldungen: " + feedback + "/" + queries);
            }
        } finally { SetWindowPos(window, new IntPtr(-2), 0,0,0,0,3); Cursor.Position = saved; }
    }
}
'@
$window = (Get-Process -Id $AppProcess).MainWindowHandle
[TestFileDrop]::Run($window, (Resolve-Path -LiteralPath $Paths).Path)
