// Run from the workspace root with cargo run -p singularity-desktop --example icons.
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};
fn render(svg: &str, px: u32, path: &str) {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut out = Pixmap::new(px, px).unwrap();
    let k = px as f32 / tree.size().width();
    resvg::render(&tree, Transform::from_scale(k, k), &mut out.as_mut());
    out.save_png(path).unwrap();
}
fn main() {
    let source = include_str!("../assets/orbit.svg");
    let art = source
        .split_once("<defs>")
        .unwrap()
        .1
        .split_once("</svg>")
        .unwrap()
        .0;
    // Reframe the banner around the center of the black hole. Compress the
    // horizontal orbit radius so that its bright arcs fit inside a square.
    let art = art.replace(
        "<ellipse ",
        r#"<ellipse transform="scale(.69 1)" stroke-width="1.55" "#,
    );
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256">
 <defs><linearGradient id="sky" x2=".8" y2="1"><stop stop-color="#34478e"/><stop offset="1" stop-color="#101736"/></linearGradient>
 <clipPath id="tile"><rect x="22" y="22" width="212" height="212" rx="48"/></clipPath></defs>
 <g clip-path="url(#tile)"><rect width="256" height="256" fill="url(#sky)"/>
 <g transform="translate(128 128) scale(1.04) translate(-180 -93)"><defs>{art}</g></g></svg>"##
    );
    render(&svg, 1024, "apps/desktop/assets/Singularity.png");
    render(&svg, 128, "assets/logo.png");
    render(
        include_str!("../assets/Tray.svg"),
        64,
        "apps/desktop/assets/Tray.png",
    );
}
