fn main() {
    // The app icon lives in rust/assets (made from icon.svg / icon-small.svg
    // by tools/make_icon.py; the window icon is include_bytes!'d from there
    // too). A missing icon fails the build instead of shipping an exe
    // without one.
    let ico = std::path::Path::new("assets/icon.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    assert!(ico.is_file(), "{} is missing", ico.display());
    // the exe's own icon in Explorer
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(&ico.to_string_lossy());
        if let Err(e) = res.compile() {
            panic!("the icon could not be embedded in the exe: {e}");
        }
    }
}
