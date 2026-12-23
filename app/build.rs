// Windows only: give the program its icon, version details and manifest.
fn main() {
    println!("cargo:rerun-if-changed=packaging/icon.ico");
    println!("cargo:rerun-if-changed=packaging/flatterscan.exe.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/icon.ico")
            .set_manifest_file("packaging/flatterscan.exe.manifest")
            .set("ProductName", "FlatterScan")
            .set("FileDescription", "FlatterScan")
            .set("CompanyName", "FlatterScan")
            .set("LegalCopyright", "MIT license");
        if let Err(e) = res.compile() {
            panic!("couldn't add the Windows icon and details: {e}");
        }
    }
}
