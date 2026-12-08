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
    cache: HashMap<(char, bool), Glyph>,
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

    pub fn glyph(&mut self, c: char, bold: bool) -> &Glyph {
        if !self.cache.contains_key(&(c, bold)) {
            let g = self.rasterize(c, bold);
            self.cache.insert((c, bold), g);
        }
        &self.cache[&(c, bold)]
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
