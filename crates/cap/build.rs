use std::{env, fs, path::Path};

use resvg::{tiny_skia, usvg};

const ICON: &str = "assets/cap.svg";

fn main() {
    println!("cargo:rerun-if-changed=assets");
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/cap.slint", config).expect("compile the windows");

    let icon = Path::new(&env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR")).join("cap.ico");
    fs::write(&icon, windows_icon(&fs::read(ICON).expect("read the icon"))).expect("write the icon");
    winresource::WindowsResource::new()
        .set_manifest_file("assets/cap.manifest")
        .set_icon(icon.to_str().expect("the build folder has a plain name"))
        .set_language(0x0809)
        .set("ProductName", "Cap Screenshot")
        .set("FileDescription", "Cap Screenshot")
        .set("OriginalFilename", "cap-snip.exe")
        .set("LegalCopyright", "MIT licence")
        .compile()
        .expect("embed the Windows resources");
}

/// An `.ico` file with a sharp picture for every size that Windows asks for.
fn windows_icon(svg: &[u8]) -> Vec<u8> {
    let tree =
        usvg::Tree::from_data(svg, &usvg::Options::default(), &usvg::Resolvers::default()).expect("parse the icon");
    let pictures = [16u32, 20, 24, 32, 40, 48, 64, 128, 256].map(|side| {
        let mut picture = tiny_skia::Pixmap::new(side, side).expect("the size is not zero");
        let scale = side as f32 / tree.size().width();
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut picture.as_mut());
        (side, picture.encode_png().expect("encode the icon"))
    });
    let mut file = vec![0, 0, 1, 0, pictures.len() as u8, 0];
    let mut offset = file.len() + pictures.len() * 16;
    for (side, png) in &pictures {
        // The format stores 256 as 0.
        let side = *side as u8;
        file.extend([side, side, 0, 0, 1, 0, 32, 0]);
        file.extend((png.len() as u32).to_le_bytes());
        file.extend((offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in &pictures {
        file.extend(png);
    }
    file
}
