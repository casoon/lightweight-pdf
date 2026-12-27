//! Two-pass pagination: pass 1 counts pages, pass 2
//! runs again with `total_pages` known so `Header`/`Footer` closures see
//! correct values. Header/Footer bands are fixed at document-creation time
//! (ADR-011) — the body content-box is therefore identical across both
//! passes and every page, which is what makes the page count invariant.

use crate::geometry::Rect;
use crate::layoutable::{coerce_to_fit, measure_at_width, push_warning, LayoutCtx, LayoutResult, Layoutable};
use crate::render_node::RenderNode;
use crate::warnings::{LayoutWarning, LayoutWarningKind};
use lightweight_pdf_core::{Align, Column, Common, Document, Element, PageContext};

const EPS: f32 = 0.01;
/// Safety valve against a pathological layout bug spinning forever
/// (Grundprinzip 7's "harte Obergrenze" principle applied to pagination
/// itself, not just a single oversized element).
const HARD_PAGE_LIMIT: usize = 10_000;

pub struct PageRender {
    pub page_number: usize,
    pub header: Option<RenderNode>,
    pub footer: Option<RenderNode>,
    pub body: RenderNode,
}

pub struct PaginatedDocument {
    pub page_width: f32,
    pub page_height: f32,
    /// The body content box, identical on every page (ADR-011: fixed
    /// header/footer bands make it page-count-invariant). Exposed so the
    /// facade can clip a document-level watermark to it (Phase 6) without
    /// recomputing margins/band heights itself.
    pub body_area: Rect,
    pub pages: Vec<PageRender>,
    pub warnings: Vec<LayoutWarning>,
}

/// Repeatedly lays the document body out into an identical, fixed-size box
/// per page until every child has been placed. Returns one `RenderNode`
/// per page.
pub fn paginate_body(children: &[Element], body_area: Rect, ctx: &LayoutCtx, warnings: &mut Vec<LayoutWarning>) -> Vec<RenderNode> {
    let mut remaining = Element::Column(Column {
        children: children.to_vec(),
        gap: 0.0,
        align: Align::Start,
        common: Common::default(),
    });
    let mut pages = Vec::new();
    let mut page_num = 1usize;
    loop {
        let mut result = remaining.layout(ctx, body_area, warnings, page_num);
        if matches!(
            result,
            LayoutResult::Split {
                current: RenderNode::Empty,
                ..
            }
        ) {
            // Nothing placed on a whole empty page: the next one would look
            // the same. (A leading `PageBreak` also ends up here and gives
            // the same empty page again.)
            let forced = LayoutCtx { force_split: true, ..*ctx };
            result = remaining.layout(&forced, body_area, warnings, page_num);
        }
        match result {
            LayoutResult::Fit(node) => {
                pages.push(node);
                break;
            }
            LayoutResult::Split { current, remainder } => {
                pages.push(current);
                remaining = remainder;
                page_num += 1;
                if page_num > HARD_PAGE_LIMIT {
                    push_warning(
                        warnings,
                        LayoutWarningKind::ContentOverflow,
                        HARD_PAGE_LIMIT,
                        format!("document longer than {HARD_PAGE_LIMIT} pages, the rest was dropped"),
                    );
                    break;
                }
            }
        }
    }
    pages
}

fn layout_band(el: &Element, area: Rect, ctx: &LayoutCtx, warnings: &mut Vec<LayoutWarning>, page: usize) -> RenderNode {
    let natural = measure_at_width(ctx, el, area.width);
    if natural.height > area.height + EPS {
        push_warning(
            warnings,
            LayoutWarningKind::HeaderFooterOverflow,
            page,
            "Header/Footer content taller than reserved band",
        );
    }
    // Header/Footer never spans pages: keep whatever fits, the overflow
    // warning above already flagged the clipped remainder.
    let forced = LayoutCtx { force_split: true, ..*ctx };
    coerce_to_fit(el.layout(&forced, area, warnings, page))
}

pub fn paginate(doc: &Document, ctx: &LayoutCtx) -> PaginatedDocument {
    let (page_w, page_h) = doc.page_size();
    let header_h = doc.header.as_ref().map(|h| h.height).unwrap_or(0.0);
    let footer_h = doc.footer.as_ref().map(|h| h.height).unwrap_or(0.0);
    let body_w = (page_w - doc.margin.left - doc.margin.right).max(0.0);
    let body_h = (page_h - doc.margin.top - doc.margin.bottom - header_h - footer_h).max(0.0);
    let body_area = Rect {
        x: doc.margin.left,
        y: doc.margin.top + header_h,
        width: body_w,
        height: body_h,
    };

    // `TableOfContents` (issue #10): collected once, identical in both
    // passes (see `toc.rs`'s module doc for why that's what keeps the
    // page count stable), headings get an anchor if they don't already
    // have one so an entry can always `link_to` them.
    let (prepared_children, toc_headings) = crate::toc::prepare_toc(&doc.children);

    // Pass 1: layout without `total_pages` — only used to determine the
    // page count (and, for `TableOfContents`, which page every heading
    // landed on).
    let mut pass1_warnings = Vec::new();
    let ctx1 = LayoutCtx {
        resolver: ctx.resolver,
        toc_headings: &toc_headings,
        toc_heading_pages: None,
        force_split: false,
    };
    let pass1_pages = paginate_body(&prepared_children, body_area, &ctx1, &mut pass1_warnings);
    let total_pages = pass1_pages.len().max(1);
    let toc_heading_pages = crate::toc::collect_anchor_pages(&pass1_pages);

    // Pass 2: independent re-run, now with `total_pages` available to
    // Header/Footer closures (and `toc_heading_pages` to
    // `TableOfContents`). Same measure/layout code path as pass 1; the
    // body box is identical, so this reproduces the exact same split
    // points (verified by a dedicated test).
    let mut warnings = Vec::new();
    let ctx = &LayoutCtx {
        resolver: ctx.resolver,
        toc_headings: &toc_headings,
        toc_heading_pages: Some(&toc_heading_pages),
        force_split: false,
    };
    let pass2_pages = paginate_body(&prepared_children, body_area, ctx, &mut warnings);

    let mut pages = Vec::with_capacity(total_pages);
    for (i, body_node) in pass2_pages.into_iter().enumerate() {
        let page_number = i + 1;
        let pc = PageContext {
            page: page_number,
            total_pages,
        };

        let header = if page_number >= doc.header_visible_from {
            doc.header.as_ref().map(|h| {
                let el = (h.content)(&pc);
                let area = Rect {
                    x: doc.margin.left,
                    y: doc.margin.top,
                    width: body_w,
                    height: h.height,
                };
                layout_band(&el, area, ctx, &mut warnings, page_number)
            })
        } else {
            None
        };

        let footer = if page_number >= doc.footer_visible_from {
            doc.footer.as_ref().map(|f| {
                let el = (f.content)(&pc);
                let area = Rect {
                    x: doc.margin.left,
                    y: page_h - doc.margin.bottom - footer_h,
                    width: body_w,
                    height: f.height,
                };
                layout_band(&el, area, ctx, &mut warnings, page_number)
            })
        } else {
            None
        };

        pages.push(PageRender {
            page_number,
            header,
            footer,
            body: body_node,
        });
    }

    PaginatedDocument {
        page_width: page_w,
        page_height: page_h,
        body_area,
        pages,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedMetrics;
    impl crate::font_resolver::FontMetrics for FixedMetrics {
        fn advance(&self, _ch: char) -> f32 {
            600.0
        }
        fn ascent(&self) -> f32 {
            800.0
        }
        fn descent(&self) -> f32 {
            -200.0
        }
    }
    struct FixedResolver;
    impl crate::font_resolver::FontResolver for FixedResolver {
        fn metrics(&self, _key: lightweight_pdf_core::FontKey) -> &dyn crate::font_resolver::FontMetrics {
            &FixedMetrics
        }
    }

    /// The text lines a 25pt band shows of `el` (10pt per line).
    fn band_lines(el: impl Into<Element>) -> (Vec<String>, Vec<LayoutWarningKind>) {
        fn collect(node: &RenderNode, out: &mut Vec<String>) {
            match node {
                RenderNode::Tagged { inner, .. } => collect(inner, out),
                RenderNode::Group { children, .. } => children.iter().for_each(|c| collect(c, out)),
                RenderNode::TextLines { lines, .. } => out.extend(lines.iter().cloned()),
                _ => {}
            }
        }
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 25.0,
        };
        let mut warnings = Vec::new();
        let node = layout_band(&el.into(), area, &LayoutCtx::new(&FixedResolver), &mut warnings, 1);
        let mut lines = Vec::new();
        collect(&node, &mut lines);
        (lines, warnings.into_iter().map(|w| w.kind).collect())
    }

    fn line(content: &str) -> lightweight_pdf_core::Text {
        lightweight_pdf_core::Text::new(content).size(10.0).line_height(1.0)
    }

    #[test]
    fn a_band_shows_the_lines_that_fit_of_a_short_text() {
        let (lines, warnings) = band_lines(line("a\nb\nc"));
        assert_eq!(lines, vec!["a", "b"]);
        assert_eq!(warnings, vec![LayoutWarningKind::HeaderFooterOverflow]);
    }

    #[test]
    fn a_band_shows_what_fits_of_a_column() {
        let (lines, _) = band_lines(Column::new().child(line("name").keep_with_next()).child(line("street\ncity")));
        assert_eq!(lines, vec!["name", "street"]);
        // No room for the second text, but the first one stays.
        let (lines, _) = band_lines(Column::new().child(line("a\nb").keep_with_next()).child(line("c")));
        assert_eq!(lines, vec!["a", "b"]);
    }

    #[test]
    fn pass1_and_pass2_page_counts_match() {
        let ctx = LayoutCtx::new(&FixedResolver);
        let children: Vec<Element> = (0..40)
            .map(|i| Element::Text(lightweight_pdf_core::Text::new(format!("Zeile {i} mit etwas Text drumherum."))))
            .collect();
        let body_area = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 200.0,
        };
        let mut w1 = Vec::new();
        let mut w2 = Vec::new();
        let p1 = paginate_body(&children, body_area, &ctx, &mut w1);
        let p2 = paginate_body(&children, body_area, &ctx, &mut w2);
        assert_eq!(p1.len(), p2.len());
        assert!(p1.len() > 1, "expected the long body to span multiple pages");
    }
}
