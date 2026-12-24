# Builds dist\Azaro Zwake.apk with the SDK and Java on D, no Gradle and nothing to download
$ErrorActionPreference = 'Stop'
$sdk = 'D:\Work\AndroidStudio_SDK'
$env:JAVA_HOME = 'D:\Work\Android Studio\jbr'
$tools = "$sdk\build-tools\36.0.0"
$jar = "$sdk\platforms\android-36\android.jar"
$here = $PSScriptRoot
$out = 'D:\Dev\build\zwake-apk'
$key = 'D:\Dev\keys\zwake.jks'

function Invoke-Step($exe) { & $exe @args; if ($LASTEXITCODE -ne 0) { throw "$exe failed" } }

if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force "$out\res\mipmap-anydpi-v26", "$out\res\drawable-xxxhdpi", "$out\res\values", "$out\classes", 'D:\Dev\keys', "$here\..\dist" | Out-Null
# The glyph at 192 of 432 (a whole step of its 32 pixel grid) stays inside every launcher's mask, on black
Add-Type -AssemblyName System.Drawing
$glyph = [Drawing.Image]::FromFile((Resolve-Path "$here\..\docs\icon\azaro-zwake-256.png").Path)
$canvas = New-Object Drawing.Bitmap 432, 432
$draw = [Drawing.Graphics]::FromImage($canvas)
$draw.InterpolationMode = 'NearestNeighbor'
$draw.PixelOffsetMode = 'Half'
$draw.DrawImage($glyph, 120, 120, 192, 192)
$canvas.Save("$out\res\drawable-xxxhdpi\glyph.png")
$draw.Dispose(); $canvas.Dispose(); $glyph.Dispose()
'<resources><color name="black">#000000</color></resources>' | Set-Content -Encoding ascii "$out\res\values\colors.xml"
'<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android"><background android:drawable="@color/black"/><foreground android:drawable="@drawable/glyph"/></adaptive-icon>' | Set-Content -Encoding ascii "$out\res\mipmap-anydpi-v26\ic_launcher.xml"
$version = (Select-String -Path "$here\..\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$p = $version.Split('.')
$code = [int]$p[0] * 10000 + [int]$p[1] * 100 + [int]$p[2]

Invoke-Step "$tools\aapt2.exe" compile --dir "$out\res" -o "$out\res.zip"
Invoke-Step "$tools\aapt2.exe" link -I $jar --manifest "$here\AndroidManifest.xml" --min-sdk-version 26 --target-sdk-version 35 --version-code $code --version-name $version -o "$out\base.apk" "$out\res.zip"
Invoke-Step "$env:JAVA_HOME\bin\javac.exe" '-Xlint:-options' --release 11 -classpath $jar -d "$out\classes" @((Get-ChildItem "$here\src\com\azaro\zwake\*.java").FullName)
$classes = (Get-ChildItem -Recurse "$out\classes" -Filter *.class).FullName
Invoke-Step "$tools\d8.bat" --release --min-api 26 --lib $jar --output $out @classes
Invoke-Step "$env:JAVA_HOME\bin\jar.exe" uf "$out\base.apk" -C $out classes.dex
Invoke-Step "$tools\zipalign.exe" -f 4 "$out\base.apk" "$out\aligned.apk"
# updates install over the old app only when signed with this same key, so it is made once and kept
if (-not (Test-Path $key)) {
    Invoke-Step "$env:JAVA_HOME\bin\keytool.exe" -genkeypair -keystore $key -storepass azarozwake -keypass azarozwake -alias zwake -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=Azaro'
}
Invoke-Step "$tools\apksigner.bat" sign --ks $key --ks-pass pass:azarozwake --out "$here\..\dist\Azaro Zwake.apk" "$out\aligned.apk"
Invoke-Step "$tools\apksigner.bat" verify "$here\..\dist\Azaro Zwake.apk"
# the app asks Zwake for this number and updates itself when it is newer
"$code" | Set-Content -Encoding ascii "$here\..\dist\Azaro Zwake.version"
Remove-Item -ErrorAction SilentlyContinue "$here\..\dist\Azaro Zwake.apk.idsig"
"built dist\Azaro Zwake.apk $version"
