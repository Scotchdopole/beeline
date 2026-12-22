fn main() {
    // Icon and name of the program file in Windows.
    println!("cargo:rerun-if-changed=../../assets/logo/beeline.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("../../assets/logo/beeline.ico").set("ProductName", "Beeline").set("FileDescription", "Beeline");
    if let Err(error) = resource.compile() {
        eprintln!("adding the icon failed: {error}");
        std::process::exit(1);
    }
    if let Err(error) = slint_build::compile("ui/slint-project.json") {
        eprintln!("compiling the Slint UI failed: {error}");
        std::process::exit(1);
    }
}
