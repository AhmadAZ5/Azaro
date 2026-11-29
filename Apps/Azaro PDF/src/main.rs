// Azaro Reader: a very light PDF and HTML reader, built from scratch.
// Release builds are a GUI app, so no console window opens next to the reader.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod annot;
mod document;
mod filter;
mod font;
mod image;
mod object;
mod platform;
mod render;
mod session;
mod ui;
mod text;
mod viewer;
mod writer;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("--png") {
        return viewer::run(args.into_iter().next());
    }
    // azaro-reader --png file.pdf [page] [out.png]: render one page without a window, for tests
    let Some(path) = args.get(1) else {
        eprintln!("usage: azaro-reader --png file.pdf [page] [out.png]");
        return;
    };
    let page: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    match document::Document::open(path) {
        Ok(d) => {
            if let (Some(out), Some(pg)) = (args.get(3), d.page(page.saturating_sub(1))) {
                match render::render_page(&d, &pg, 1.5) {
                    Some(pm) => { let _ = pm.save_png(out); }
                    None => eprintln!("page too large"),
                }
            }
            println!("{} pages{}{}", d.page_count(), if d.recovered { " (recovered)" } else { "" }, if d.is_encrypted() { " (encrypted)" } else { "" });
        }
        Err(e) => eprintln!("error: {e}"),
    }
}
