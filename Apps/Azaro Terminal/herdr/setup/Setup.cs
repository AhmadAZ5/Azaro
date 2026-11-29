using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Web.Script.Serialization;

class Setup
{
    // Each embedded file and where it goes in the Herdr home. A new mod is one more line
    static readonly string[] Files = {
        "mods/azaro-usage/main.js",
        "mods/azaro-usage/mod.json",
        "mods/azaro-usage/parse.js",
        "themes/azaro.json",
    };

    static int Main(string[] args)
    {
        if (args.Length > 0 && args[0] == "--test") return Test();
        int code = Run();
        Console.WriteLine();
        Console.WriteLine("Press Enter to close");
        Console.ReadLine();
        return code;
    }

    static int Run()
    {
        Console.WriteLine("Azaro setup for Herdr");
        string exe = FindHerdr();
        if (exe == null) { Console.WriteLine("Herdr app not found. Install it from https://github.com/herdrdev/herdr-app first"); return 1; }

        string home = Environment.GetEnvironmentVariable("HERDR_APP_HOME");
        if (string.IsNullOrEmpty(home))
            home = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".config", "herdr-app");
        string layout = Path.Combine(home, "layouts", "azaro.json");

        // Herdr replaces its own layouts on every start, so azaro must be a clone, and an existing one is the user's to keep
        if (!File.Exists(layout))
        {
            Console.WriteLine("Making layout azaro from main");
            if (Herdr(exe, "do layout.clone \"{\\\"name\\\":\\\"main\\\",\\\"as\\\":\\\"azaro\\\"}\"") != 0 || !File.Exists(layout))
            {
                Console.WriteLine("Couldn't make the layout. Open Herdr, then run this setup again");
                return 1;
            }
        }

        var asm = Assembly.GetExecutingAssembly();
        foreach (string f in Files)
        {
            string to = Path.Combine(home, f.Replace('/', Path.DirectorySeparatorChar));
            Directory.CreateDirectory(Path.GetDirectoryName(to));
            using (Stream src = asm.GetManifestResourceStream(f))
            using (FileStream dst = File.Create(to)) src.CopyTo(dst);
            Console.WriteLine("Copied " + f);
        }

        string json = File.ReadAllText(layout);
        File.WriteAllText(layout + ".bak", json);
        File.WriteAllText(layout, SetTheme(json, "azaro"));
        Console.WriteLine("Theme azaro set on layout azaro (old copy in azaro.json.bak)");

        if (Herdr(exe, "check \"" + Path.Combine(home, "mods", "azaro-usage") + "\"") != 0)
        {
            Console.WriteLine("The usage bar failed its check, see above");
            return 1;
        }
        Console.WriteLine("Done. In Herdr, switch to the azaro layout with Ctrl+Shift+L");
        return 0;
    }

    // Parses and rewrites the layout so only the root theme changes, whatever else the user has in it
    static string SetTheme(string json, string theme)
    {
        var js = new JavaScriptSerializer { MaxJsonLength = int.MaxValue };
        var root = js.Deserialize<Dictionary<string, object>>(json);
        root["theme"] = theme;
        return js.Serialize(root);
    }

    static string FindHerdr()
    {
        string local = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", "herdr-app", "herdr-app.exe");
        if (File.Exists(local)) return local;
        foreach (string dir in (Environment.GetEnvironmentVariable("PATH") ?? "").Split(Path.PathSeparator))
        {
            try { string p = Path.Combine(dir.Trim('"'), "herdr-app.exe"); if (File.Exists(p)) return p; } catch (ArgumentException) { }
        }
        return null;
    }

    static int Herdr(string exe, string args)
    {
        var psi = new ProcessStartInfo(exe, args) { UseShellExecute = false };
        using (var p = Process.Start(psi)) { p.WaitForExit(); return p.ExitCode; }
    }

    static int Test()
    {
        string got = SetTheme("{\"id\":\"r\",\"theme\":\"ink\",\"children\":[{\"id\":\"a\",\"size\":{\"px\":46}}]}", "azaro");
        string want = "{\"id\":\"r\",\"theme\":\"azaro\",\"children\":[{\"id\":\"a\",\"size\":{\"px\":46}}]}";
        if (got != want) { Console.WriteLine("FAIL\n" + got); return 1; }
        foreach (string f in Files)
            if (Assembly.GetExecutingAssembly().GetManifestResourceStream(f) == null) { Console.WriteLine("FAIL missing " + f); return 1; }
        Console.WriteLine("setup checks passed");
        return 0;
    }
}
