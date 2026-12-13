// Build script: embeds the icon and file info into the Windows exe
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "Garry's Mod Cleaner")
            .set("FileDescription", "Garry's Mod Cleaner")
            .set("LegalCopyright", "");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Could not embed icon: {e}");
        }
    }
}
