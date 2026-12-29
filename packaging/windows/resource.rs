// The icon and the name that Windows shows. Included by the build script of each program.
fn main() {
    println!("cargo::rerun-if-changed=../../assets/icons/byebytes.ico");
    println!("cargo::rerun-if-changed=../../packaging/windows/resource.rs");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/icons/byebytes.ico").set("ProductName", "Byebytes").set("FileDescription", NAME);
        if let Err(e) = resource.compile() {
            println!("cargo::error=the Windows icon could not be added: {e}");
        }
    }
}
