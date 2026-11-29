@echo off
rem Builds Azaro Herdr Setup.exe with the C# compiler that ships with Windows
set OUT=%~dp0..\..
cd /d "%~dp0.."
%WINDIR%\Microsoft.NET\Framework64\v4.0.30319\csc.exe /nologo /optimize /out:"%OUT%\Azaro Herdr Setup.exe" /r:System.Web.Extensions.dll ^
 /resource:mods\azaro-usage\main.js,mods/azaro-usage/main.js ^
 /resource:mods\azaro-usage\mod.json,mods/azaro-usage/mod.json ^
 /resource:mods\azaro-usage\parse.js,mods/azaro-usage/parse.js ^
 /resource:themes\azaro.json,themes/azaro.json ^
 setup\Setup.cs && "%OUT%\Azaro Herdr Setup.exe" --test
