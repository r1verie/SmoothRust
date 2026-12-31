//! Packs the languages: together they are more than most of the program's other data, and only one of them is ever used.
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=src/lang");
    let out = std::env::var_os("OUT_DIR").unwrap();
    for f in std::fs::read_dir("src/lang").unwrap().map(|f| f.unwrap().path()) {
        let text = std::fs::read_to_string(&f).unwrap().replace("\r\n", "\n");
        // Of the others only the lines at the top are read, to find the one Windows is in: these stay as they are.
        let head: usize = text.split_inclusive('\n').take_while(|l| l.starts_with('@')).map(str::len).sum();
        let to = Path::new(&out).join(f.file_stem().unwrap());
        std::fs::write(to.with_extension("head"), &text[..head]).unwrap();
        std::fs::write(to.with_extension("texts"), miniz_oxide::deflate::compress_to_vec(&text.as_bytes()[head..], 10)).unwrap();
    }
}
