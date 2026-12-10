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
foreach ($app in Get-ChildItem $PSScriptRoot -Directory) {
    # the exe carries its own logo, so the shortcut needs no icon of its own
    $exe = Join-Path $app.FullName "dist\$($app.Name).exe"
    if (-not (Test-Path $exe)) { continue }
    $link = $shell.CreateShortcut((Join-Path $menu "$($app.Name).lnk"))
    $link.TargetPath = $exe
    $link.WorkingDirectory = Split-Path $exe
    # an app may keep a private icon on this PC only (art made from assets we cannot ship)
    $local = Join-Path $app.FullName 'art\local.ico'
    $link.IconLocation = if (Test-Path $local) { "$local,0" } else { "$exe,0" }
    $link.Save()
    $kept += "$($app.Name).lnk"
    "added $($app.Name)"
}
Get-ChildItem $menu -Filter *.lnk | Where-Object { $kept -notcontains $_.Name } | ForEach-Object { Remove-Item $_.FullName; "dropped $($_.BaseName)" }
