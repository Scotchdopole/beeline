fn main() {
    if let Err(error) = slint_build::compile("ui/slint-project.json") {
        eprintln!("compiling the Slint UI failed: {error}");
        std::process::exit(1);
    }
}
