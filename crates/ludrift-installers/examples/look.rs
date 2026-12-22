//! Shows what Ludrift sees in files: `cargo run -p ludrift-installers --example look -- FILE…`

fn main() {
    for f in std::env::args().skip(1) {
        match ludrift_installers::look(std::path::Path::new(&f)) {
            Ok(mut l) => {
                l.license = l.license.map(|t| t.chars().take(80).collect());
                println!("{}", serde_json::to_string_pretty(&l).unwrap_or_default());
            }
            Err(e) => println!("{e}"),
        }
    }
}
