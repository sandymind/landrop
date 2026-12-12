fn main() {
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("../icon.ico", "1");
    res.set("FileDescription", "LanDrop");
    res.set("ProductName", "LanDrop");
    res.set("CompanyName", "Sandy Mind");
    res.set("LegalCopyright", "© 2026 Sandy Mind");
    res.compile().expect("resource");
    println!("cargo:rerun-if-changed=../icon.ico");
}
