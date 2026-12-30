//! nsh may build this crate from a generated manifest in its own workspace, where
//! `CARGO_MANIFEST_DIR` is not this folder. It records the real one in `nsh-source-dir`.

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    let dir = match std::fs::read_to_string(format!("{manifest}/nsh-source-dir")) {
        Ok(dir) => {
            println!("cargo:rerun-if-changed=nsh-source-dir");
            dir.trim().to_string()
        }
        Err(_) => {
            println!("cargo:rerun-if-changed=build.rs");
            manifest
        }
    };
    println!("cargo:rustc-env=FORGE_UI_CRATE_DIR={dir}");
}
