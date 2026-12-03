// Puts brand/logo/apps/pdf/azaro-pdf.ico into the Windows exe as icon 1: the exe in Explorer, and the window icon in viewer.rs.
// Icon 2 is for the documents, so a .pdf does not look like the program that opens it (README: how to point Windows at it)
use std::{env, path::PathBuf, process::Command};

const ICO: &str = "../../brand/logo/apps/pdf/azaro-pdf.ico";
const FILE_ICO: &str = "../../brand/logo/apps/pdf/azaro-pdf-file.ico";
const NAME: &str = "Azaro Reader"; // ship the exe as "Azaro Reader.exe" (CLAUDE.md rule 7)

/// The name Windows shows for the app in Task Manager, the taskbar and Open with, instead of the file name
fn version_info() -> String {
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let nums = v.split('.').chain(["0"]).take(4).collect::<Vec<_>>().join(",");
    format!(
        "1 VERSIONINFO FILEVERSION {nums} PRODUCTVERSION {nums}\nBEGIN\nBLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\n\
         VALUE \"CompanyName\", \"Azaro\"\nVALUE \"FileDescription\", \"{NAME}\"\nVALUE \"ProductName\", \"{NAME}\"\n\
         VALUE \"FileVersion\", \"{v}\"\nVALUE \"ProductVersion\", \"{v}\"\nVALUE \"OriginalFilename\", \"{NAME}.exe\"\n\
         END\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n"
    )
}

fn main() {
    println!("cargo:rerun-if-changed={ICO}");
    println!("cargo:rerun-if-changed={FILE_ICO}");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join(ICO);
    let file_ico = ico.with_file_name("azaro-pdf-file.ico");
    let Some(rc) = find_rc().filter(|_| ico.exists() && file_ico.exists()) else {
        // A missing icon must never break a contributor's build, the exe just keeps the default icon
        println!("cargo:warning=building without the Azaro icon (needs rc.exe from the Windows SDK, or set RC to its path)");
        return;
    };
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let (script, res) = (out.join("azaro.rc"), out.join("azaro.res"));
    let quoted = |p: &PathBuf| p.display().to_string().replace('\\', "\\\\");
    std::fs::write(&script, format!("1 ICON \"{}\"\n2 ICON \"{}\"\n{}", quoted(&ico), quoted(&file_ico), version_info())).unwrap();
    let ok = Command::new(&rc).arg("/nologo").arg("/fo").arg(&res).arg(&script).status().is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        println!("cargo:warning=rc.exe failed, building without the Azaro icon");
    }
}

fn find_rc() -> Option<PathBuf> {
    if let Ok(p) = env::var("RC") {
        return Some(p.into());
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin").ok()?
        .filter_map(|e| Some(e.ok()?.path().join(r"x64\rc.exe")))
        .filter(|p| p.exists())
        .collect();
    found.sort(); // SDK folders are versions like 10.0.26100.0, so the last one is the newest
    found.pop()
}
