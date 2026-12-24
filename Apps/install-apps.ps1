# Puts every built Azaro app in the Start Menu so Windows search finds it, for this user only, no admin
# .\install-apps.ps1            add or refresh, apps you deleted lose their shortcut
# .\install-apps.ps1 -Remove    take them all away
# A new app needs nothing: build it to Apps\<name>\dist\<name>.exe and run this again
param([switch]$Remove)
$ErrorActionPreference = 'Stop'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Azaro'
if ($Remove) {
    if (Test-Path $menu) { Remove-Item $menu -Recurse -Force }
    'removed the Azaro shortcuts'
    return
}
New-Item -ItemType Directory -Force $menu | Out-Null
$shell = New-Object -ComObject WScript.Shell
$kept = @()
# terminal apps run inside Azaro Terminal, so no cmd window ever opens for them
$terminal = Join-Path $PSScriptRoot 'Azaro Terminal\dist\Azaro Terminal.exe'
$consoleApps = @('Azaro Zwake Code')
foreach ($app in Get-ChildItem $PSScriptRoot -Directory) {
    # an app may ship a terminal version beside its window, like Azaro Zwake Code beside Azaro Zwake
    $targets = @(
        @{ Name = $app.Name; Exe = (Join-Path $app.FullName "dist\$($app.Name).exe") },
        @{ Name = "$($app.Name) Code"; Exe = (Join-Path $app.FullName "dist\$($app.Name) Code.exe") }
    )
    foreach ($t in $targets) {
        # the exe carries its own logo, so the shortcut needs no icon of its own
        $exe = $t.Exe
        if (-not (Test-Path $exe)) { continue }
        $link = $shell.CreateShortcut((Join-Path $menu "$($t.Name).lnk"))
        $link.TargetPath = $exe
        $link.Arguments = ''
        if (($consoleApps -contains $t.Name) -and (Test-Path $terminal)) {
            $link.TargetPath = $terminal
            $link.Arguments = "`"$exe`""
        }
        $link.WorkingDirectory = Split-Path $exe
        # an app may keep a private icon on this PC only (art made from assets we cannot ship)
        $local = Join-Path $app.FullName 'art\local.ico'
        $link.IconLocation = if (Test-Path $local) { "$local,0" } else { "$exe,0" }
        $link.Save()
        $kept += "$($t.Name).lnk"
        "added $($t.Name)"
    }
}
Get-ChildItem $menu -Filter *.lnk | Where-Object { $kept -notcontains $_.Name } | ForEach-Object { Remove-Item $_.FullName; "dropped $($_.BaseName)" }
