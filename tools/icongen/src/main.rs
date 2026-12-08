//! Turns assets/myterm.png (the master logo) into a multi-size Windows .ico,
//! assets/logo-512.png and the assets/wordmark.png banner.
//! Run from the repo root:  cargo run --release --manifest-path tools/icongen/Cargo.toml
use image::imageops::FilterType;
use image::{Rgba, RgbaImage};
use resvg::tiny_skia::{Pixmap, PixmapPaint, Transform};
use resvg::usvg::{FontdbResolver, Options, Resolvers, Tree};
use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;

/// The master has an opaque white background: flood-fill it from the edges and turn it
/// transparent, un-blending the anti-aliased rim against the tile's border color.
fn cut_background(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    let edge_gray = |p: &Rgba<u8>| {
        let [r, g, b, _] = p.0;
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        mx - mn < 24 && mn > 61
    };
    let mut seen = vec![false; (w * h) as usize];
    let mut q = VecDeque::new();
    for x in 0..w {
        q.push_back((x, 0));
        q.push_back((x, h - 1));
    }
    for y in 0..h {
        q.push_back((0, y));
        q.push_back((w - 1, y));
    }
    while let Some((x, y)) = q.pop_front() {
        let i = (y * w + x) as usize;
        if seen[i] || !edge_gray(img.get_pixel(x, y)) {
            continue;
        }
        seen[i] = true;
        let p = img.get_pixel_mut(x, y);
        let v = (p.0[0] as u32 + p.0[1] as u32 + p.0[2] as u32) / 3;
        // pixel = a*rim + (1-a)*white, with rim = #333333
        let a = ((255 - v.min(255)) * 255 / (255 - 0x33)).min(255);
        *p = Rgba([0x33, 0x33, 0x33, a as u8]);
        if x > 0 { q.push_back((x - 1, y)); }
        if y > 0 { q.push_back((x, y - 1)); }
        if x + 1 < w { q.push_back((x + 1, y)); }
        if y + 1 < h { q.push_back((x, y + 1)); }
    }
}

/// Crop to the visible tile and center it on a square canvas with a small margin.
fn square_crop(img: &RgbaImage, margin: f32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p.0[3] > 8 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    let side = (x1 - x0 + 1).max(y1 - y0 + 1);
    let full = (side as f32 * (1.0 + 2.0 * margin)).round() as u32;
    let mut out = RgbaImage::new(full, full);
    let ox = (full - (x1 - x0 + 1)) / 2;
    let oy = (full - (y1 - y0 + 1)) / 2;
    for y in y0..=y1 {
        for x in x0..=x1 {
            out.put_pixel(ox + x - x0, oy + y - y0, *img.get_pixel(x, y));
        }
    }
    out
}

fn png_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut v = Vec::new();
    img.write_to(&mut Cursor::new(&mut v), image::ImageFormat::Png).unwrap();
    v
}

/// 32-bit BGRA icon image: BITMAPINFOHEADER (double height), bottom-up pixels, AND mask.
fn dib_bytes(img: &RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let mask_row = w.div_ceil(32) * 4;
    let mut v = Vec::new();
    for x in [40u32, w, h * 2] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&1u16.to_le_bytes()); // planes
    v.extend_from_slice(&32u16.to_le_bytes()); // bpp
    v.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    v.extend_from_slice(&(w * h * 4 + mask_row * h).to_le_bytes());
    v.extend_from_slice(&[0u8; 16]); // ppm x/y, colors used/important
    for y in (0..h).rev() {
        for x in 0..w {
            let [r, g, b, a] = img.get_pixel(x, y).0;
            v.extend_from_slice(&[b, g, r, a]);
        }
    }
    for y in (0..h).rev() {
        let mut row = vec![0u8; mask_row as usize];
        for x in 0..w {
            if img.get_pixel(x, y).0[3] == 0 {
                row[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        v.extend_from_slice(&row);
    }
    v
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
    let mut master = image::open("assets/myterm.png").expect("run from repo root").to_rgba8();
    cut_background(&mut master);
    let logo = square_crop(&master, 0.02);

    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
    // PNG entries are only understood everywhere at 256px; smaller sizes use classic DIBs.
    let entries: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&s| {
            let img = image::imageops::resize(&logo, s, s, FilterType::Lanczos3);
            (s, if s >= 256 { png_bytes(&img) } else { dib_bytes(&img) })
        })
        .collect();
    write_ico("assets/icon.ico", &entries);
    let logo512 = image::imageops::resize(&logo, 512, 512, FilterType::Lanczos3);
    logo512.save("assets/logo-512.png").unwrap();

    // Linux: hicolor theme icons for the .desktop entry, and raw RGBA for the X11 window icon.
    for s in [32u32, 48, 64, 128, 256] {
        let dir = format!("packaging/linux/icons/{s}x{s}");
        fs::create_dir_all(&dir).unwrap();
        image::imageops::resize(&logo, s, s, FilterType::Lanczos3).save(format!("{dir}/myterm.png")).unwrap();
    }
    fs::write("assets/icon-64.rgba", image::imageops::resize(&logo, 64, 64, FilterType::Lanczos3).into_raw()).unwrap();

    // Wordmark: banner + text rendered by resvg, logo composited on the left.
    let fonts = FontdbResolver::system();
    let resolvers = Resolvers { font: &fonts, ..Resolvers::default() };
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 300" width="1000" height="300">
  <rect width="1000" height="300" rx="36" fill="#0b1220"/>
  <text x="300" y="168" font-family="Segoe UI" font-weight="600" font-size="112" fill="#e6edf3" letter-spacing="-2">myterm</text>
  <text x="304" y="228" font-family="Segoe UI" font-size="34" fill="#00dd00" letter-spacing="6">FAST · TINY · YOURS</text>
</svg>"##;
    let tree = Tree::from_str(svg, &Options::default(), &resolvers).unwrap();
    let mut banner = Pixmap::new(1000, 300).unwrap();
    resvg::render(&tree, Transform::identity(), &mut banner.as_mut());
    let icon = Pixmap::decode_png(&png_bytes(&image::imageops::resize(&logo, 230, 230, FilterType::Lanczos3))).unwrap();
    banner.draw_pixmap(40, 35, icon.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    fs::write("assets/wordmark.png", banner.encode_png().unwrap()).unwrap();

    println!("wrote assets/icon.ico, logo-512.png, wordmark.png, icon-64.rgba, packaging/linux/icons");
}
