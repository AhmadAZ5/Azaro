// Azaro Reader: a very light PDF and HTML reader, built from scratch.
mod document;
mod filter;
mod object;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        println!("Azaro Reader (early development)\nusage: azaro-reader file.pdf");
        return;
    };
    match document::Document::open(&path) {
        Ok(d) => println!("{} pages{}{}", d.page_count(), if d.recovered { " (recovered)" } else { "" }, if d.is_encrypted() { " (encrypted)" } else { "" }),
        Err(e) => eprintln!("error: {e}"),
    }
}
