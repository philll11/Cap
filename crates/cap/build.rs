fn main() {
    println!("cargo:rerun-if-changed=assets/cap.manifest");
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/cap.slint", config).expect("compile the windows");
    winresource::WindowsResource::new()
        .set_manifest_file("assets/cap.manifest")
        .set_language(0x0809)
        .set("ProductName", "Cap Screenshot")
        .set("FileDescription", "Cap Screenshot")
        .set("OriginalFilename", "cap-snip.exe")
        .set("LegalCopyright", "MIT licence")
        .compile()
        .expect("embed the Windows resources");
}
