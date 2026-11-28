// Azaro Reader: a very light PDF and HTML reader, built from scratch.
mod document;
mod filter;
mod font;
mod object;
mod render;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        println!("Azaro Reader (early development)\nusage: azaro-reader file.pdf");
        return;
    };
    let page: usize = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let out = std::env::args().nth(3);
    match document::Document::open(&path) {
        Ok(d) => {
            if let (Some(out), Some(pg)) = (out, d.page(page.saturating_sub(1))) {
                match render::render_page(&d, &pg, 1.5) {
                    Some(pm) => { let _ = pm.save_png(&out); }
                    None => eprintln!("page too large"),
                }
            }
            println!("{} pages{}{}", d.page_count(), if d.recovered { " (recovered)" } else { "" }, if d.is_encrypted() { " (encrypted)" } else { "" });
        }
        Err(e) => eprintln!("error: {e}"),
    }
}
