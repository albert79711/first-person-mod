// The DLL's exports are those of Windows' own winmm.dll (winmm.def), so it can also sit beside
// a runtime's exe as winmm.dll and pass every call on. The mods folder is the normal way in.
fn main() {
    let def = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("winmm.def");
    println!("cargo:rerun-if-changed={}", def.display());
    println!("cargo:rustc-cdylib-link-arg=/DEF:{}", def.display());
}
