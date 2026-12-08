//! Renders assets/logo.svg into PNGs, a multi-size Windows .ico and a wordmark banner.
//! Run from the repo root:  cargo run --release --manifest-path tools/icongen/Cargo.toml
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{FontdbResolver, Options, Resolvers, Tree};
use std::fs;

fn render(tree: &Tree, w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let s = tree.size();
    let scale = (w as f32 / s.width()).min(h as f32 / s.height());
    resvg::render(tree, Transform::from_scale(scale, scale), &mut pm.as_mut());
    pm
}

fn write_ico(path: &str, pngs: &[(u32, Vec<u8>)]) {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (size, data) in pngs {
        let b = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[b, b, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in pngs {
        out.extend_from_slice(data);
    }
    fs::write(path, out).unwrap();
}

fn main() {
    let fonts = FontdbResolver::system();
    let resolvers = Resolvers { font: &fonts, ..Resolvers::default() };
    let opt = Options::default();

    let svg = fs::read_to_string("assets/logo.svg").expect("run from repo root");
    let tree = Tree::from_str(&svg, &opt, &resolvers).unwrap();

    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
    let pngs: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, render(&tree, s, s).encode_png().unwrap())).collect();
    write_ico("assets/icon.ico", &pngs);
    fs::write("assets/logo-512.png", render(&tree, 512, 512).encode_png().unwrap()).unwrap();

    // Wordmark: icon + name, reusing the logo body inside a wider canvas.
    let inner = svg
        .split_once('>')
        .map(|(_, rest)| rest.trim_end().trim_end_matches("</svg>"))
        .unwrap();
    let wordmark = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 300" width="1000" height="300">
  <rect width="1000" height="300" rx="36" fill="#0f111a"/>
  <g transform="translate(40,40) scale(0.859)">{inner}</g>
  <text x="300" y="168" font-family="Segoe UI" font-weight="600" font-size="112" fill="#c0caf5" letter-spacing="-2">myterm</text>
  <text x="304" y="228" font-family="Segoe UI" font-size="34" fill="#565f89" letter-spacing="6">FAST · TINY · YOURS</text>
</svg>"##
    );
    let wtree = Tree::from_str(&wordmark, &opt, &resolvers).unwrap();
    fs::write("assets/wordmark.png", render(&wtree, 1000, 300).encode_png().unwrap()).unwrap();

    println!("wrote assets/icon.ico, assets/logo-512.png, assets/wordmark.png");
}
