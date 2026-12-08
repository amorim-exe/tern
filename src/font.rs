use crate::config::FontCfg;
use fontdue::{Font, FontSettings};
use std::collections::HashMap;

pub struct Glyph {
    pub w: usize,
    pub h: usize,
    pub xmin: i32,
    pub ymin: i32,
    pub bitmap: Vec<u8>,
}

/// Fonts + one shared glyph cache for every tab.
pub struct Fonts {
    regular: Font,
    bold: Option<Font>,
    /// Fallback fonts are loaded lazily, the first time a glyph is missing.
    fallback: Vec<(String, Option<Option<Font>>)>,
    size: f32,
    pub cell_w: u32,
    pub cell_h: u32,
    /// Baseline offset from the top of a cell.
    pub baseline: i32,
    cache: HashMap<(char, bool, bool), Glyph>,
}

/// Embedded default: DejaVu Sans Mono (the open font Apple's Menlo is derived from).
const BUILTIN: &[u8] = include_bytes!("../assets/fonts/DejaVuSansMono.ttf");
const BUILTIN_BOLD: &[u8] = include_bytes!("../assets/fonts/DejaVuSansMono-Bold.ttf");

fn load_font(path: &str) -> Result<Font, String> {
    let bytes = match path {
        "builtin" => BUILTIN.to_vec(),
        "builtin-bold" => BUILTIN_BOLD.to_vec(),
        _ => std::fs::read(path).map_err(|e| format!("font '{path}': {e}"))?,
    };
    Font::from_bytes(bytes, FontSettings::default()).map_err(|e| format!("font '{path}': {e}"))
}

impl Fonts {
    pub fn new(cfg: &FontCfg, size: f32) -> Result<Fonts, String> {
        let regular = load_font(&cfg.path)?;
        let bold = cfg.bold_path.as_deref().and_then(|p| load_font(p).ok());
        let lm = regular
            .horizontal_line_metrics(size)
            .ok_or("font has no horizontal metrics")?;
        let cell_w = regular.metrics('M', size).advance_width.round().max(1.0) as u32;
        let natural = lm.ascent - lm.descent;
        let cell_h = (natural * cfg.line_height.max(1.0)).ceil().max(1.0) as u32;
        let baseline = (((cell_h as f32 - natural) / 2.0) + lm.ascent).round() as i32;
        Ok(Fonts {
            regular,
            bold,
            fallback: cfg.fallback.iter().map(|p| (p.clone(), None)).collect(),
            size,
            cell_w,
            cell_h,
            baseline,
            cache: HashMap::new(),
        })
    }

    pub fn glyph(&mut self, c: char, bold: bool, italic: bool) -> &Glyph {
        let key = (c, bold, italic);
        if !self.cache.contains_key(&key) {
            let mut g = self.rasterize(c, bold);
            if italic {
                g = self.slant(g);
            }
            self.cache.insert(key, g);
        }
        &self.cache[&key]
    }

    /// Synthetic italic: shear the glyph to the right, pivoting around mid x-height so it
    /// stays centered in its cell. Rows are shifted by fractional pixels with linear
    /// interpolation, so edges stay smooth.
    fn slant(&self, g: Glyph) -> Glyph {
        const SLANT: f32 = 0.2; // ~11°, like most real italics
        if g.w == 0 || g.h == 0 {
            return g;
        }
        let pivot = self.baseline as f32 * 0.35;
        // Pixel center height above the baseline for bitmap row r.
        let shift = |r: usize| SLANT * ((g.h as i32 + g.ymin - r as i32) as f32 - 0.5 - pivot);
        let (lo, hi) = (shift(g.h - 1).floor() as i32, shift(0).ceil() as i32);
        let w = g.w + (hi - lo) as usize + 1;
        let mut bitmap = vec![0u8; w * g.h];
        for r in 0..g.h {
            let s = shift(r) - lo as f32;
            let (i, f) = (s.floor() as usize, s.fract());
            let out = &mut bitmap[r * w..(r + 1) * w];
            for (c, &a) in g.bitmap[r * g.w..(r + 1) * g.w].iter().enumerate() {
                let a = a as f32;
                let left = out[c + i] as f32 + a * (1.0 - f);
                out[c + i] = left.min(255.0) as u8;
                let right = out[c + i + 1] as f32 + a * f;
                out[c + i + 1] = right.min(255.0) as u8;
            }
        }
        Glyph { w, h: g.h, xmin: g.xmin + lo, ymin: g.ymin, bitmap }
    }

    fn rasterize(&mut self, c: char, bold: bool) -> Glyph {
        let size = self.size;
        let to_glyph = |(m, bitmap): (fontdue::Metrics, Vec<u8>)| Glyph {
            w: m.width,
            h: m.height,
            xmin: m.xmin,
            ymin: m.ymin,
            bitmap,
        };
        if bold {
            if let Some(b) = &self.bold {
                if b.lookup_glyph_index(c) != 0 {
                    return to_glyph(b.rasterize(c, size));
                }
            }
        }
        if self.regular.lookup_glyph_index(c) != 0 {
            return to_glyph(self.regular.rasterize(c, size));
        }
        for (path, slot) in self.fallback.iter_mut() {
            let font = slot.get_or_insert_with(|| load_font(path).ok());
            if let Some(f) = font {
                if f.lookup_glyph_index(c) != 0 {
                    return to_glyph(f.rasterize(c, size));
                }
            }
        }
        to_glyph(self.regular.rasterize(c, size))
    }
}
