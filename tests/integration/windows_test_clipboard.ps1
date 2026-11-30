param([switch]$Clear, [string]$TestText, [Parameter(Position=0, ValueFromRemainingArguments=$true)][string[]]$Paths)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
if ($TestText) {
    if (!$Clear) { [Windows.Forms.Clipboard]::SetText($TestText) }
    elseif ([Windows.Forms.Clipboard]::GetText() -ceq $TestText) { [Windows.Forms.Clipboard]::Clear() }
    return
}
$files = [System.Collections.Specialized.StringCollection]::new()
$files.AddRange([string[]](Resolve-Path -LiteralPath $Paths).Path)
if ($Clear) {
    # Clear only our own list; the clipboard may have changed since Ctrl+V.
    $current = [Windows.Forms.Clipboard]::GetFileDropList()
    if (($current -join [char]0) -ceq ($files -join [char]0)) {
        [Windows.Forms.Clipboard]::Clear()
    }
} else {
    [Windows.Forms.Clipboard]::SetFileDropList($files)
}
