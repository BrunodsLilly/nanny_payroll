//! Documents from `nanny_document` as PDF: the PDF adapter of the [`DocumentRenderer`] port.
//!
//! US Letter portrait, one embedded font family (a subset of Noto Sans Regular and Bold, SIL
//! Open Font License 1.1, see `fonts/README.md`), written with `pdf-writer`. Each font is a
//! Type 0 font over the TrueType file with a ToUnicode map, so the text can be searched and
//! copied. Headings, facts, lines of money with right-aligned amounts, grids, wrapped
//! paragraphs and page breaks; every page repeats the document's title and numbers itself.
//! Slots render nothing. A character the font lacks is drawn, and extracted, as `?`.
//!
//! Pure and deterministic: no I/O, no clock, no randomness, no threads, no system fonts. The
//! metadata holds the document's title (never a name) and nothing else: no author, no dates,
//! no file id.

mod face;
mod layout;

use face::Face;
use layout::{Color, Op};
use miniz_oxide::deflate::compress_to_vec_zlib;
use nanny_document::{Document, DocumentRenderer, Rendered};
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::rc::Rc;

const REGULAR: &[u8] = include_bytes!("../fonts/NotoSans-Regular.subset.ttf");
const BOLD: &[u8] = include_bytes!("../fonts/NotoSans-Bold.subset.ttf");

/// US Letter, in points.
pub const PAGE_WIDTH: f32 = 612.0;
pub const PAGE_HEIGHT: f32 = 792.0;

/// Fixed compression level, so the same document always gives the same bytes.
const DEFLATE_LEVEL: u8 = 6;

/// Documents as PDF files. Build it once and reuse it (clones share the parsed fonts and their
/// compressed streams, made on the first render).
#[derive(Clone)]
pub struct PdfRenderer {
    regular: Rc<Face>,
    bold: Rc<Face>,
}

impl Default for PdfRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for PdfRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PdfRenderer")
    }
}

/// The two fonts as the pages name them, and how the files name them (a subset tag, then the
/// family's PostScript name).
const FONTS: [(&str, &str); 2] = [
    ("F1", "NPAYRG+NotoSans-Regular"),
    ("F2", "NPAYBD+NotoSans-Bold"),
];

impl PdfRenderer {
    pub fn new() -> PdfRenderer {
        PdfRenderer {
            regular: Rc::new(Face::new(REGULAR).expect("the embedded regular font parses")),
            bold: Rc::new(Face::new(BOLD).expect("the embedded bold font parses")),
        }
    }

    fn face(&self, bold: bool) -> &Face {
        if bold { &self.bold } else { &self.regular }
    }

    /// The PDF bytes of `doc`.
    pub fn pdf(&self, doc: &Document) -> Vec<u8> {
        let pages = layout::layout(doc, &|s: &str, bold, size| self.face(bold).width(s, size));

        let mut next = Ref::new(1);
        let mut alloc = || next.bump();
        let catalog = alloc();
        let tree = alloc();
        let info = alloc();
        let fonts: Vec<Ref> = FONTS.iter().map(|_| alloc()).collect();
        let page_ids: Vec<(Ref, Ref)> = pages.iter().map(|_| (alloc(), alloc())).collect();

        let mut pdf = Pdf::new();
        pdf.catalog(catalog).pages(tree);
        pdf.document_info(info).title(TextStr(&doc.title));
        pdf.pages(tree)
            .kids(page_ids.iter().map(|(p, _)| *p))
            .count(pages.len() as i32);

        for (ops, (page_id, content_id)) in pages.iter().zip(&page_ids) {
            let mut page = pdf.page(*page_id);
            page.media_box(Rect::new(0.0, 0.0, PAGE_WIDTH, PAGE_HEIGHT))
                .parent(tree)
                .contents(*content_id);
            let mut res = page.resources();
            let mut f = res.fonts();
            for ((name, _), id) in FONTS.iter().zip(&fonts) {
                f.pair(Name(name.as_bytes()), *id);
            }
            f.finish();
            res.finish();
            page.finish();
            let content = compress_to_vec_zlib(&self.content(ops), DEFLATE_LEVEL);
            pdf.stream(*content_id, &content)
                .filter(Filter::FlateDecode);
        }

        for (((_, base), id), face) in FONTS.iter().zip(&fonts).zip([&*self.regular, &*self.bold]) {
            write_font(&mut pdf, &mut alloc, *id, base, face);
        }
        pdf.finish()
    }

    /// The content stream of one page. PDF's origin is the bottom left; the layout's the top.
    fn content(&self, ops: &[Op]) -> Vec<u8> {
        let mut c = Content::new();
        let mut color = None;
        let mut set = |c: &mut Content, col: Color| {
            if color != Some(col) {
                c.set_fill_rgb(
                    col.0 as f32 / 255.0,
                    col.1 as f32 / 255.0,
                    col.2 as f32 / 255.0,
                );
                color = Some(col);
            }
        };
        for op in ops {
            match op {
                Op::Text {
                    x,
                    baseline,
                    size,
                    bold,
                    color: col,
                    text,
                } => {
                    set(&mut c, *col);
                    let font = FONTS[*bold as usize].0;
                    c.begin_text()
                        .set_font(Name(font.as_bytes()), *size)
                        .next_line(*x, PAGE_HEIGHT - baseline)
                        .show(Str(&self.face(*bold).encode(text)))
                        .end_text();
                }
                Op::Rule {
                    x,
                    y,
                    width,
                    height,
                    color: col,
                } => {
                    set(&mut c, *col);
                    c.rect(*x, PAGE_HEIGHT - y - height, *width, *height)
                        .fill_nonzero();
                }
            }
        }
        c.finish().to_vec()
    }
}

/// A Type 0 font over the embedded TrueType file: CIDs are glyph ids (Identity-H, Identity
/// CIDToGIDMap), with widths and a ToUnicode map.
fn write_font(pdf: &mut Pdf, alloc: &mut impl FnMut() -> Ref, id: Ref, base: &str, face: &Face) {
    let cid = alloc();
    let descriptor = alloc();
    let cmap = alloc();
    let file = alloc();
    let base = Name(base.as_bytes());
    let system = SystemInfo {
        registry: Str(b"Adobe"),
        ordering: Str(b"Identity"),
        supplement: 0,
    };

    pdf.type0_font(id)
        .base_font(base)
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid)
        .to_unicode(cmap);

    let mut cid_font = pdf.cid_font(cid);
    cid_font
        .subtype(CidFontType::Type2)
        .base_font(base)
        .system_info(system)
        .font_descriptor(descriptor)
        .cid_to_gid_map_predefined(Name(b"Identity"));
    cid_font
        .widths()
        .consecutive(0, face.widths.iter().copied());
    cid_font.finish();

    let [x0, y0, x1, y1] = face.bbox;
    pdf.font_descriptor(descriptor)
        .name(base)
        .flags(FontFlags::NON_SYMBOLIC)
        .bbox(Rect::new(x0, y0, x1, y1))
        .italic_angle(0.0)
        .ascent(face.ascent)
        .descent(face.descent)
        .cap_height(face.cap_height)
        .stem_v(if base.0.ends_with(b"Bold") {
            140.0
        } else {
            80.0
        })
        .font_file2(file);

    let (map, data) = face.streams.get_or_init(|| {
        let mut map = UnicodeCmap::new(Name(b"Custom"), system);
        for (g, c) in &face.unicode {
            map.pair(*g, *c);
        }
        (
            compress_to_vec_zlib(&map.finish(), DEFLATE_LEVEL),
            compress_to_vec_zlib(face.data, DEFLATE_LEVEL),
        )
    });
    pdf.cmap(cmap, map).filter(Filter::FlateDecode);

    pdf.stream(file, data)
        .filter(Filter::FlateDecode)
        .pair(Name(b"Length1"), face.data.len() as i32);
}

impl DocumentRenderer for PdfRenderer {
    fn render(&self, doc: &Document) -> Rendered {
        Rendered {
            bytes: self.pdf(doc),
            mime: "application/pdf",
            extension: "pdf",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanny_document::{Block, Kind, Styles, Text};

    /// Each font's streams are compressed on the first render and reused after.
    #[test]
    fn fonts_are_compressed_once_per_renderer() {
        let doc = Document {
            title: "Cache".into(),
            kind: Kind::Statement,
            blocks: vec![Block::Paragraph {
                text: Text::plain("Hello"),
                styles: Styles::PLAIN,
            }],
        };
        let r = PdfRenderer::new();
        let ptrs = |r: &PdfRenderer| {
            [&r.regular, &r.bold].map(|f| {
                let (m, d) = f.streams.get().expect("streams made by the first render");
                (m.as_ptr(), d.as_ptr())
            })
        };
        assert!(r.regular.streams.get().is_none() && r.bold.streams.get().is_none());
        let first = r.pdf(&doc);
        let before = ptrs(&r);
        assert_eq!(r.clone().pdf(&doc), first);
        assert_eq!(ptrs(&r), before, "streams compressed again");
    }
}
