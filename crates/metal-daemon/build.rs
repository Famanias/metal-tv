/// Gives the program its icon, made as described in `packaging/metal-tv.rc`.
fn main() {
    let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/metal-tv.res");
    println!("cargo:rerun-if-changed={icon}");
    println!("cargo:rustc-link-arg-bins={icon}");
}
