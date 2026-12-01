param([switch]$Snapshot, [string]$Directory, [string]$ExistingWindows, [switch]$RequireMatch)
$ErrorActionPreference = 'Stop'
$shell = New-Object -ComObject Shell.Application

function ExplorerViews {
    try { $windows = $shell.Windows() } catch [System.UnauthorizedAccessException] {
        if ($RequireMatch) { throw }
        return
    } catch [System.Runtime.InteropServices.COMException] {
        if ($RequireMatch) { throw }
        return
    }
    foreach ($view in $windows) {
        try {
            if ([IO.Path]::GetFileName($view.FullName) -ieq 'explorer.exe') { Write-Output -NoEnumerate $view }
        } catch [System.Runtime.InteropServices.COMException] { }
    }
}

if ($Snapshot) {
    foreach ($view in (ExplorerViews)) { [string]$view.HWND }
    return
}

$before = @($ExistingWindows -split ',')
$expected = (Get-Item -LiteralPath $Directory).FullName
$tabName = [IO.Path]::GetFileName($expected)
$observed = $false
$deadline = [DateTime]::UtcNow.AddSeconds($(if ($RequireMatch) { 15 } else { 5 }))
do {
    $views = @(ExplorerViews)
    $matched = @($views | Where-Object {
        try { $_.Document.Folder.Self.Path -ieq $expected }
        catch [System.Runtime.InteropServices.COMException] { $false }
    })
    if ($observed -and !$matched.Count) { return }
    if ($matched.Count -and !$observed) {
        $view = $matched[0]
        $handle = [string]$view.HWND
        $observed = $true
        Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
        $element = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr][long]$handle)
        $tabs = $element.FindAll(
            [System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                [System.Windows.Automation.ControlType]::TabItem))
        $siblingViews = @($views | Where-Object { [string]$_.HWND -eq $handle })
        if ($handle -notin $before -and $tabs.Count -le 1 -and $siblingViews.Count -eq 1) {
            # A new single-view window, opened by this export.
            $view.Quit()
        } else {
            # Keep all other tabs in pre-existing or shared Windows 11 windows.
            # The temporary directory has a unique leaf as well as a unique full path.
            $ourTabs = @($tabs | Where-Object { $_.Current.Name -eq $tabName })
            if ($ourTabs.Count -ne 1) { throw "Eigener Explorer-Tab für $expected ist nicht eindeutig." }
            $buttons = $ourTabs[0].FindAll(
                [System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    [System.Windows.Automation.ControlType]::Button))
            $closers = @($buttons | Where-Object {
                $_.Current.AutomationId -match 'Close' -or $_.Current.Name -match 'Close|Schlie'
            })
            if ($closers.Count -ne 1) { throw "Schließen-Schaltfläche für den eigenen Explorer-Tab fehlt." }
            $closers[0].GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
        }
    }
    Start-Sleep -Milliseconds 150
} while ([DateTime]::UtcNow -lt $deadline)
if ($observed) { throw "Die Explorer-Ansicht für $expected wurde nicht geschlossen." }
if ($RequireMatch) { throw "Die Explorer-Ansicht für $expected wurde nicht gefunden." }
