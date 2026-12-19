//! One embedded font: its character map, advance widths and metrics, read once with skrifa.
//! Text is mapped to glyphs here, one glyph per character (Latin text needs no shaping); a
//! character the font lacks becomes the glyph of `?`.

use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, Size};
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};

pub(crate) struct Face {
    pub(crate) data: &'static [u8],
    /// Character to glyph id.
    glyphs: HashMap<char, u16>,
    /// Advance of every glyph, in thousandths of an em (PDF glyph space).
    pub(crate) widths: Vec<f32>,
    question: u16,
    /// Glyph to the character it stands for, for the ToUnicode map (the lowest character
    /// when several share a glyph, like the space and the no-break space).
    pub(crate) unicode: BTreeMap<u16, char>,
    /// In thousandths of an em.
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    pub(crate) cap_height: f32,
    pub(crate) bbox: [f32; 4],
    /// The deflated font file and ToUnicode map, made on first use and the same in every PDF.
    pub(crate) streams: OnceCell<(Vec<u8>, Vec<u8>)>,
}

impl Face {
    pub(crate) fn new(data: &'static [u8]) -> Option<Face> {
        let f = skrifa::FontRef::new(data).ok()?;
        let m = f.metrics(Size::unscaled(), LocationRef::default());
        let scale = 1000.0 / m.units_per_em as f32;
        let metrics = f.glyph_metrics(Size::unscaled(), LocationRef::default());
        let widths = (0..m.glyph_count)
            .map(|g| metrics.advance_width(g.into()).unwrap_or(0.0) * scale)
            .collect();
        let mut glyphs = HashMap::new();
        let mut unicode = BTreeMap::new();
        for (cp, gid) in f.charmap().mappings() {
            let (Some(c), Ok(g)) = (char::from_u32(cp), u16::try_from(gid.to_u32())) else {
                continue;
            };
            glyphs.insert(c, g);
            unicode
                .entry(g)
                .and_modify(|u: &mut char| *u = (*u).min(c))
                .or_insert(c);
        }
        let question = *glyphs.get(&'?')?;
        let b = m.bounds?;
        Some(Face {
            data,
            glyphs,
            widths,
            question,
            unicode,
            ascent: m.ascent * scale,
            descent: m.descent * scale,
            cap_height: m.cap_height.unwrap_or(m.ascent) * scale,
            bbox: [
                b.x_min * scale,
                b.y_min * scale,
                b.x_max * scale,
                b.y_max * scale,
            ],
            streams: OnceCell::new(),
        })
    }

    pub(crate) fn glyph(&self, c: char) -> u16 {
        self.glyphs.get(&c).copied().unwrap_or(self.question)
    }

    /// The width of `s` at `size` points.
    pub(crate) fn width(&self, s: &str, size: f32) -> f32 {
        s.chars()
            .map(|c| self.widths[self.glyph(c) as usize])
            .sum::<f32>()
            * size
            / 1000.0
    }

    /// `s` as two-byte glyph ids (the Identity-H encoding).
    pub(crate) fn encode(&self, s: &str) -> Vec<u8> {
        s.chars()
            .flat_map(|c| self.glyph(c).to_be_bytes())
            .collect()
    }
}
