# Adds "Open in Zwake" to the folder right click menu, for this user only, no admin
# .\install-menu.ps1            add
# .\install-menu.ps1 -Remove    take it away again
param([switch]$Remove)
$ErrorActionPreference = 'Stop'
$zwake = Join-Path $PSScriptRoot 'dist\Azaro Zwake Code.exe'
$terminal = Join-Path (Split-Path $PSScriptRoot) 'Azaro Terminal\dist\Azaro Terminal.exe'
$icon = Join-Path $PSScriptRoot 'docs\icon\azaro-zwake.ico'
# "Directory" is right clicking a folder, "Background" is the empty space inside one
$keys = 'Software\Classes\Directory\shell\AzaroZwake', 'Software\Classes\Directory\Background\shell\AzaroZwake'

if ($Remove) {
    foreach ($key in $keys) { [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($key, $false) }
    'removed "Open in Zwake"'
    return
}
foreach ($file in $zwake, $terminal, $icon) { if (-not (Test-Path $file)) { throw "missing: $file" } }
# Terminal joins its command line without quoting the program, so Zwake's path carries its own quotes.
# "%V\." keeps a drive root like D:\ from swallowing the closing quote
$command = "`"$terminal`" `"\`"$zwake\`"`" --folder `"%V\.`""
foreach ($key in $keys) {
    $item = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($key)
    $item.SetValue('', 'Open in Zwake')
    $item.SetValue('Icon', $icon)
    $item.CreateSubKey('command').SetValue('', $command)
}
'added "Open in Zwake", on Windows 11 it is under "Show more options"'
