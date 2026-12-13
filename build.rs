use std::fs;
use std::path::Path;

const TARGETS: [(&str, &str); 2] = [("tests", "suite.rs"), ("timing", "timing.rs")];

fn main() {
    for (folder, listing) in TARGETS {
        list(folder, listing);
    }
}

fn list(folder: &str, listing: &str) {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
    println!("cargo:rerun-if-changed={}", tests.display());
    let mut names: Vec<String> = fs::read_dir(&tests)
        .unwrap_or_else(|error| panic!("wanted the {folder} folder: {error}"))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .filter_map(|path| path.file_stem()?.to_str().map(String::from))
        .collect();
    names.sort();
    let modules: String = names.iter().map(|name| format!("#[path = {:?}]\nmod {name};\n", tests.join(format!("{name}.rs")))).collect();
    let out = Path::new(&std::env::var("OUT_DIR").expect("wanted OUT_DIR")).join(listing);
    fs::write(out, modules).unwrap_or_else(|error| panic!("wanted the {listing} module list written: {error}"));
}
