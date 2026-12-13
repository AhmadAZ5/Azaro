// Azaro Reader: a very light PDF and HTML reader, built from scratch.
// Release builds are a GUI app, so no console window opens next to the reader.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod annot;
mod document;
mod filter;
mod font;
mod html;
mod image;
mod note;
mod notepane;
mod object;
mod platform;
mod render;
mod session;
mod ui;
mod text;
mod viewer;
mod worker;
mod writer;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("--png") {
        let first = args.into_iter().next();
        if platform::send_to_existing(first.as_deref()) {
            return;
        }
        return viewer::run(first);
    }
    // azaro-reader --png file.pdf [page] [out.png]: render one page without a window, for tests
    let Some(path) = args.get(1) else {
        eprintln!("usage: azaro-reader --png file.pdf [page] [out.png]");
        return;
    };
    let page: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    if path.to_ascii_lowercase().ends_with(".html") || path.to_ascii_lowercase().ends_with(".htm") {
        match html::HtmlDoc::open(path, platform::MEM_LIMIT) {
            Ok(h) => {
                if let Some(out) = args.get(3) {
                    let p = page.saturating_sub(1);
                    let w = (html::PAGE_W * 1.5).ceil() as u32;
                    let ht = (html::PAGE_H * 1.5).ceil() as u32;
                    if let Some(pm) = h.render_region(p, 1.5, 0, 0, w, ht) {
                        let _ = pm.save_png(out);
                    }
                }
                println!("{} pages (html)", h.page_count());
            }
            Err(e) => eprintln!("error: {e}"),
        }
        return;
    }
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
