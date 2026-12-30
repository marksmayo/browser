fn main() {
    println!("cargo:rerun-if-changed=assets/swish.ico");
    // The icon that Windows shows for the program.
    #[cfg(windows)]
    if let Err(e) = winresource::WindowsResource::new().set_icon("assets/swish.ico").set("ProductName", "Swish").set("FileDescription", "Swish").compile() {
        println!("cargo:warning=the program will have no icon: {e}");
    }
}
