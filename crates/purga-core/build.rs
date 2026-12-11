//! Rebuilds the crate when a built-in definition file is added or removed.

// `include_dir!` tracks only the files it found, unless its `nightly` feature is on.
//  https://github.com/Michael-F-Bryan/include_dir/blob/d742c6fffce99ee89da91b934e7ce6fb2a82680c/macros/src/lib.rs#L263-L266
fn main() {
    println!("cargo::rerun-if-changed=definitions");
}
