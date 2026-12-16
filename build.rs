//! Embeds the icon and file properties into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico")
        .set("FileDescription", "B1 Launcher")
        .set("ProductName", "B1 Launcher");
    if let Err(e) = res.compile() {
        // A missing resource compiler must not break the build: the exe
        // simply gets the default icon.
        println!("cargo:warning=failed to embed Windows resources: {e}");
    }
}
