//! Font subsetting/embedding and text-line rendering — the `render`
//! module's font-facing half; `super::tree` handles non-text drawing
//! (rects/lines/images).

use super::{pdf_rect_y, to_rgb, RenderCtx, RenderError};
use crate::fonts::{FontRegistry, RegisteredFont};
use lightweight_pdf_core::{Align, FontKey, TextStyle, Watermark};
use lightweight_pdf_fonts::{EmbeddedFontMetrics, FontSubset};
use lightweight_pdf_layout::{align_offset, PageRender, Rect, RenderNode, RichLine};
use lightweight_pdf_writer::{CidFont, ContentBuilder, PdfDocument, TextRotation};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn collect_chars_in_node(node: &RenderNode, used: &mut HashMap<FontKey, BTreeSet<char>>) {
    match node {
        RenderNode::Empty | RenderNode::Rect { .. } | RenderNode::Line { .. } | RenderNode::Image { .. } | RenderNode::Qr { .. } => {}
        RenderNode::Group { children, .. } => {
            for child in children {
                collect_chars_in_node(child, used);
            }
        }
        RenderNode::Tagged { inner, .. } => collect_chars_in_node(inner, used),
        RenderNode::TextLines { style, lines, .. } => {
            let set = used.entry(style.font).or_default();
            for line in lines {
                set.extend(line.chars());
            }
        }
        RenderNode::RichTextLines { lines, .. } => {
            for line in lines {
                for word in &line.words {
                    let set = used.entry(word.style.font).or_default();
                    set.extend(word.text.chars());
                    // `render_rich_text_lines` advances by this font's space
                    // between words; words never contain one, so it has to
                    // be embedded explicitly.
                    set.insert(' ');
                }
            }
        }
    }
}

pub(super) fn collect_chars_in_page(page: &PageRender, used: &mut HashMap<FontKey, BTreeSet<char>>) {
    if let Some(header) = &page.header {
        collect_chars_in_node(header, used);
    }
    collect_chars_in_node(&page.body, used);
    if let Some(footer) = &page.footer {
        collect_chars_in_node(footer, used);
    }
}

/// `Text::anchor(name)` targets, resolved to a concrete `(page_index, y)`
/// once the whole document is laid out — needs the finished, already-paginated
/// `RenderNode` tree (final page numbers, final positions), so this walks
/// `paginated.pages` once *before* the per-page render loop in
/// `render_document`, not during layout itself.
fn collect_anchors_in_node(node: &RenderNode, page_index: usize, page_height: f32, anchors: &mut HashMap<String, (usize, f32)>) {
    match node {
        RenderNode::Group { children, .. } => {
            for child in children {
                collect_anchors_in_node(child, page_index, page_height, anchors);
            }
        }
        RenderNode::Tagged { inner, .. } => collect_anchors_in_node(inner, page_index, page_height, anchors),
        RenderNode::TextLines {
            anchor: Some(name), area, ..
        } => {
            // First occurrence wins: a reused anchor name is a caller bug
            // either way, and "jump to the first one" degrades sanely.
            anchors.entry(name.clone()).or_insert((page_index, page_height - area.y));
        }
        _ => {}
    }
}

pub(super) fn collect_anchors_in_page(page: &PageRender, page_index: usize, page_height: f32, anchors: &mut HashMap<String, (usize, f32)>) {
    if let Some(header) = &page.header {
        collect_anchors_in_node(header, page_index, page_height, anchors);
    }
    collect_anchors_in_node(&page.body, page_index, page_height, anchors);
    if let Some(footer) = &page.footer {
        collect_anchors_in_node(footer, page_index, page_height, anchors);
    }
}

/// One `Text::outline_level` occurrence, flat and in document order — the
/// input `build_outline_tree` nests into `PdfOutlineNode`s.
struct HeadingEntry {
    level: u8,
    title: String,
    page_index: usize,
    y: f32,
}

fn collect_headings_in_node(node: &RenderNode, page_index: usize, page_height: f32, out: &mut Vec<HeadingEntry>) {
    match node {
        RenderNode::Group { children, .. } => {
            for child in children {
                collect_headings_in_node(child, page_index, page_height, out);
            }
        }
        RenderNode::Tagged { inner, .. } => collect_headings_in_node(inner, page_index, page_height, out),
        RenderNode::TextLines {
            outline_level: Some(level),
            lines,
            area,
            ..
        } => {
            out.push(HeadingEntry {
                level: *level,
                // Headings essentially never wrap, but join defensively
                // rather than dropping continuation lines from the title.
                title: lines.join(" "),
                page_index,
                y: page_height - area.y,
            });
        }
        _ => {}
    }
}

fn collect_headings_in_page(page: &PageRender, page_index: usize, page_height: f32, out: &mut Vec<HeadingEntry>) {
    if let Some(header) = &page.header {
        collect_headings_in_node(header, page_index, page_height, out);
    }
    collect_headings_in_node(&page.body, page_index, page_height, out);
    if let Some(footer) = &page.footer {
        collect_headings_in_node(footer, page_index, page_height, out);
    }
}

/// Walks every page collecting `Text::outline_level` occurrences (needs
/// the finished, already-paginated tree, same reasoning as
/// `collect_anchors_in_page`), then nests them into a `/Outlines` tree by
/// level: an entry becomes a child of the nearest preceding entry with a
/// strictly lower level, or a new root if there is none (a level-3
/// heading with no prior level-1/2 heading just becomes a root — no
/// error, no required level sequence, matches "derive it, don't validate
/// it").
pub(super) fn build_outline(pages: &[PageRender], page_height: f32) -> Vec<lightweight_pdf_writer::PdfOutlineNode> {
    let mut entries = Vec::new();
    for (page_index, page) in pages.iter().enumerate() {
        collect_headings_in_page(page, page_index, page_height, &mut entries);
    }
    let mut roots: Vec<lightweight_pdf_writer::PdfOutlineNode> = Vec::new();
    let mut stack: Vec<(u8, Vec<usize>)> = Vec::new();

    fn navigate_mut<'a>(
        roots: &'a mut [lightweight_pdf_writer::PdfOutlineNode],
        path: &[usize],
    ) -> &'a mut lightweight_pdf_writer::PdfOutlineNode {
        let (first, rest) = path.split_first().expect("path is never empty");
        let mut node = &mut roots[*first];
        for &i in rest {
            node = &mut node.children[i];
        }
        node
    }

    for entry in entries {
        while matches!(stack.last(), Some(&(top_level, _)) if top_level >= entry.level) {
            stack.pop();
        }
        let node = lightweight_pdf_writer::PdfOutlineNode {
            title: entry.title.clone(),
            page_index: entry.page_index,
            y: entry.y,
            children: Vec::new(),
        };
        let path = match stack.last() {
            Some((_, parent_path)) => {
                let parent = navigate_mut(&mut roots, parent_path);
                parent.children.push(node);
                let mut child_path = parent_path.clone();
                child_path.push(parent.children.len() - 1);
                child_path
            }
            None => {
                roots.push(node);
                vec![roots.len() - 1]
            }
        };
        stack.push((entry.level, path));
    }
    roots
}

/// A font actually embedded in the output: its PDF resource/font index,
/// the character-to-CID mapping content streams encode text with (CID ==
/// the subset's own glyph ID, `CIDToGIDMap /Identity`), and the per-GID
/// widths/ascent needed to position text — taken from the *subset* itself
/// so positioning always matches exactly what got embedded.
pub(super) struct EmbeddedFont {
    index: usize,
    char_to_gid: BTreeMap<char, u16>,
    ascent_1000: f32,
    widths_1000_by_gid: Vec<f32>,
}

fn encode_cid(line: &str, char_to_gid: &BTreeMap<char, u16>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(line.chars().count() * 2);
    for ch in line.chars() {
        let gid = char_to_gid.get(&ch).copied().unwrap_or(0); // .notdef fallback
        bytes.extend_from_slice(&gid.to_be_bytes());
    }
    bytes
}

fn line_width_pt(font: &EmbeddedFont, size: f32, line: &str) -> f32 {
    let sum_1000: f32 = line
        .chars()
        .map(|ch| {
            let gid = font.char_to_gid.get(&ch).copied().unwrap_or(0);
            // `gid` is a `u16`; widening to `usize` is lossless.
            font.widths_1000_by_gid.get(usize::from(gid)).copied().unwrap_or(0.0)
        })
        .sum();
    sum_1000 / 1000.0 * size
}

/// Looks up the embedded font for `key` and its PDF resource name together
/// (`None` means that weight had nothing usable subset — callers treat that
/// as a silent no-op rather than an error).
fn font_resource(embedded: &HashMap<FontKey, EmbeddedFont>, key: FontKey) -> Option<(&EmbeddedFont, String)> {
    let font = embedded.get(&key)?;
    Some((font, PdfDocument::font_resource_name(font.index)))
}

/// A justified gap over this many times the font's natural space width
/// falls back to left-aligned instead of visibly stretching a short line
/// across a wide column (the "Obergrenze, sonst Rückfall auf Start" safety
/// rule for `Align::Justify`).
const MAX_JUSTIFY_GAP_MULTIPLIER: f32 = 3.0;

/// `Text::url`/`Text::link_to`, resolved: at most one of the two ever
/// produces an annotation, `url` taking priority when both are set (see
/// `Text::link_to`'s doc comment in `lightweight-pdf-core`).
pub(super) enum LinkTarget<'a> {
    None,
    Uri(&'a str),
    Anchor(&'a str),
}

impl<'a> LinkTarget<'a> {
    pub(super) fn from_text(url: Option<&'a str>, link_to: Option<&'a str>) -> Self {
        match (url, link_to) {
            (Some(uri), _) => LinkTarget::Uri(uri),
            (None, Some(anchor)) => LinkTarget::Anchor(anchor),
            (None, None) => LinkTarget::None,
        }
    }
}

pub(super) fn render_text_lines(
    area: &Rect,
    style: &TextStyle,
    lines: &[String],
    paragraph_end: &[bool],
    line_height_pt: f32,
    target: LinkTarget,
    ctx: &mut RenderCtx,
) {
    let Some((font, resource)) = font_resource(ctx.embedded, style.font) else {
        return; // font had nothing usable subset (shouldn't happen for a font that produced text, defensive only)
    };
    let ascent_pt = font.ascent_1000 / 1000.0 * style.size;
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let line_top = area.y + i as f32 * line_height_pt;
        let baseline_pdf_y = ctx.page_height - (line_top + ascent_pt);

        // Never stretch a paragraph's real last line (Grundprinzip of
        // Justify, not tracked as a numbered principle elsewhere): typeset
        // convention, also what keeps a one-line paragraph left-aligned.
        let is_paragraph_end = paragraph_end.get(i).copied().unwrap_or(true);
        let extra_gap = (style.align == Align::Justify && !is_paragraph_end)
            .then(|| justify_word_gap(font, style.size, line, area.width))
            .flatten();

        let (x0, x1) = if let Some(extra_gap) = extra_gap {
            let run = LineFont {
                font,
                resource: &resource,
                style,
            };
            draw_justified_line(&run, line, area.x, baseline_pdf_y, extra_gap, ctx);
            (area.x, area.x + area.width)
        } else {
            let line_width = line_width_pt(font, style.size, line);
            let x = area.x + align_offset(style.align, area.width, line_width);
            let bytes = encode_cid(line, &font.char_to_gid);
            ctx.cb.text(&resource, style.size, x, baseline_pdf_y, to_rgb(style.color), &bytes);
            (x, x + line_width)
        };

        let action = match target {
            LinkTarget::Uri(uri) => Some(lightweight_pdf_writer::PdfLinkAction::Uri(uri.to_string())),
            // A dangling `link_to` (typo, anchor never registered) degrades
            // to plain, non-clickable text rather than failing the render —
            // consistent with `font_resource`'s "nothing usable, no-op"
            // treatment above.
            LinkTarget::Anchor(name) => ctx
                .anchors
                .get(name)
                .map(|&(page_index, y)| lightweight_pdf_writer::PdfLinkAction::GoTo { page_index, y }),
            LinkTarget::None => None,
        };
        if let Some(action) = action {
            let y0 = ctx.page_height - (line_top + line_height_pt);
            let y1 = ctx.page_height - line_top;
            ctx.annotations.push(lightweight_pdf_writer::PdfLinkAnnotation {
                rect: (x0, y0, x1, y1),
                action,
            });
        }
    }
}

/// Draws a `Text::rich(..)` paragraph's wrapped lines — mirrors
/// `render_text_lines` but each word carries its own style, so the font
/// resource and color can switch mid-line and the shared baseline comes
/// from the line's own precomputed `ascent_pt` (the tallest word's ascent)
/// rather than one style's ascent. No `Align::Justify` and no
/// link/anchor annotations — out of scope for V1 rich text (see
/// `layout_rich_text` in the layout crate).
pub(super) fn render_rich_text_lines(area: &Rect, align: Align, lines: &[RichLine], ctx: &mut RenderCtx) {
    let mut line_top = area.y;
    for line in lines {
        if !line.words.is_empty() {
            let baseline_pdf_y = ctx.page_height - (line_top + line.ascent_pt);

            let mut natural_width = 0.0f32;
            for (i, word) in line.words.iter().enumerate() {
                if let Some((font, _)) = font_resource(ctx.embedded, word.style.font) {
                    if i > 0 && word.space_before {
                        natural_width += line_width_pt(font, word.style.size, " ");
                    }
                    natural_width += line_width_pt(font, word.style.size, &word.text);
                }
            }
            let mut cursor_x = area.x + align_offset(align, area.width, natural_width);

            for (i, word) in line.words.iter().enumerate() {
                let Some((font, resource)) = font_resource(ctx.embedded, word.style.font) else {
                    continue; // nothing usable subset for this word's font (defensive only)
                };
                if i > 0 && word.space_before {
                    cursor_x += line_width_pt(font, word.style.size, " ");
                }
                let bytes = encode_cid(&word.text, &font.char_to_gid);
                ctx.cb.text(
                    &resource,
                    word.style.size,
                    cursor_x,
                    baseline_pdf_y,
                    to_rgb(word.style.color),
                    &bytes,
                );
                cursor_x += line_width_pt(font, word.style.size, &word.text);
            }
        }
        line_top += line.height;
    }
}

/// Extra space to insert at each inter-word gap of `line` so it spans
/// exactly `target_width`, or `None` if it shouldn't be stretched at all
/// (a single word — no gap to distribute into — or a gap that would
/// exceed `MAX_JUSTIFY_GAP_MULTIPLIER` times the font's normal space
/// width).
fn justify_word_gap(font: &EmbeddedFont, size: f32, line: &str, target_width: f32) -> Option<f32> {
    let word_count = line.split(' ').count();
    if word_count < 2 {
        return None;
    }
    let natural_width = line_width_pt(font, size, line);
    let extra_total = (target_width - natural_width).max(0.0);
    let gap_count = (word_count - 1) as f32;
    let extra_per_gap = extra_total / gap_count;
    let space_width = line_width_pt(font, size, " ");
    if space_width > 0.0 && extra_per_gap > space_width * MAX_JUSTIFY_GAP_MULTIPLIER {
        return None;
    }
    Some(extra_per_gap)
}

/// The trio every text-showing op needs, bundled so it travels as one
/// parameter instead of three.
struct LineFont<'a> {
    font: &'a EmbeddedFont,
    resource: &'a str,
    style: &'a TextStyle,
}

/// Draws `line` word by word starting at `x0`, each word after the first
/// shifted right by the previous word's width plus the font's natural
/// space width plus `extra_gap`. Composite (Type0/CID) fonts can't use
/// the PDF `Tw` word-spacing operator — it applies only to the
/// single-byte code 32, never to a multi-byte code (PDF 32000-1 9.3.3),
/// and this crate always encodes CIDs as 2 bytes — so each word becomes
/// its own positioned text-showing op instead of one `Tw`-adjusted run.
fn draw_justified_line(run: &LineFont, line: &str, x0: f32, baseline_y: f32, extra_gap: f32, ctx: &mut RenderCtx) {
    let space_width = line_width_pt(run.font, run.style.size, " ");
    let mut cursor_x = x0;
    for word in line.split(' ') {
        let bytes = encode_cid(word, &run.font.char_to_gid);
        ctx.cb
            .text(run.resource, run.style.size, cursor_x, baseline_y, to_rgb(run.style.color), &bytes);
        cursor_x += line_width_pt(run.font, run.style.size, word) + space_width + extra_gap;
    }
}

/// Draws the document-wide watermark centered on `body_area`, clipped to
/// it — never the header/footer bands (`plan/phases/phase-6-business-
/// polish.md` step 2's explicit requirement). A missing font entry (the
/// watermark's chars somehow weren't subset) is a silent no-op rather than
/// an error: a decorative stamp failing to draw must not fail the whole
/// render.
pub(super) fn draw_watermark(
    watermark: &Watermark,
    body_area: Rect,
    page_height: f32,
    embedded: &HashMap<FontKey, EmbeddedFont>,
    cb: &mut ContentBuilder,
) {
    let Some((font, resource)) = font_resource(embedded, watermark.font) else {
        return;
    };
    let bytes = encode_cid(&watermark.text, &font.char_to_gid);
    let half_width = line_width_pt(font, watermark.size, &watermark.text) / 2.0;
    let cx = body_area.x + body_area.width / 2.0;
    let cy_layout = body_area.y + body_area.height / 2.0;
    let cy_pdf = page_height - cy_layout;

    cb.save();
    cb.clip_rect(
        body_area.x,
        pdf_rect_y(page_height, body_area.y, body_area.height),
        body_area.width,
        body_area.height,
    );
    cb.text_rotated(
        &resource,
        watermark.size,
        TextRotation {
            cx,
            cy: cy_pdf,
            angle_deg: watermark.rotation_deg,
            half_width,
        },
        to_rgb(watermark.color),
        &bytes,
    );
    cb.restore();
}

/// Builds the `CidFont` `pdf.add_font` needs from one subsetted weight —
/// factored out of `embed_fonts` so that function's own complexity reflects
/// the per-weight loop, not this struct's field count too.
fn cid_font(entry: &RegisteredFont, metrics: &EmbeddedFontMetrics, subset: FontSubset) -> CidFont {
    CidFont {
        base_font: entry.base_font_name.to_string(),
        to_unicode: subset.char_to_gid.iter().map(|(&ch, &gid)| (gid, ch)).collect(),
        subset_bytes: subset.font_data,
        widths: subset.widths_1000,
        ascent: metrics.ascent,
        descent: metrics.descent,
        cap_height: metrics.cap_height,
        italic_angle: metrics.italic_angle,
        bbox: metrics.bbox,
        is_italic: metrics.is_italic,
        is_bold: metrics.is_bold,
    }
}

/// Subsets and embeds each font weight actually used in the document
/// (`used_chars`), registering it with `pdf` and returning the lookup
/// `render_node`/`draw_watermark` need to translate `RenderNode::TextLines`
/// into content-stream text ops.
pub(super) fn embed_fonts(
    pdf: &mut PdfDocument,
    fonts: &FontRegistry,
    used_chars: &HashMap<FontKey, BTreeSet<char>>,
) -> Result<HashMap<FontKey, EmbeddedFont>, RenderError> {
    let mut embedded: HashMap<FontKey, EmbeddedFont> = HashMap::new();
    // Deterministic order: `used_chars` is a `HashMap`, whose iteration
    // order varies per instance (a fresh random seed every `HashMap::new()`,
    // even within one process) — iterating it directly would make font
    // embedding order, and therefore every PDF object number from here on,
    // pick a different order per render call despite identical content.
    // Two structurally-identical documents (or the same document rendered
    // twice) must still produce byte-identical output.
    let mut keys: Vec<FontKey> = used_chars.keys().copied().collect();
    keys.sort_by_key(|k| k.0);
    for key in keys {
        let chars = &used_chars[&key];
        if chars.is_empty() {
            continue;
        }
        let entry = fonts.get(key).ok_or(RenderError::MissingFont(key))?;
        let subset = lightweight_pdf_fonts::subset_font(&entry.font_data, chars)?;
        let metrics = entry.metrics();
        let char_to_gid = subset.char_to_gid.clone();
        let widths_1000_by_gid = subset.widths_1000.clone();
        let index = pdf.add_font(cid_font(entry, metrics, subset));
        embedded.insert(
            key,
            EmbeddedFont {
                index,
                char_to_gid,
                ascent_1000: metrics.ascent,
                widths_1000_by_gid,
            },
        );
    }
    Ok(embedded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lightweight_pdf_layout::StyledWord;

    #[test]
    fn rich_text_embeds_the_space_of_every_span_font() {
        let word = |text: &str, font| StyledWord {
            text: text.to_string(),
            style: TextStyle::new().font(font),
            space_before: true,
        };
        let node = RenderNode::RichTextLines {
            area: Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 20.0,
            },
            align: Align::Start,
            lines: vec![RichLine {
                words: vec![word("plain", FontKey::SANS_REGULAR), word("bold", FontKey::SANS_BOLD)],
                height: 12.0,
                ascent_pt: 9.0,
            }],
        };
        let mut used = HashMap::new();
        collect_chars_in_node(&node, &mut used);
        assert!(used[&FontKey::SANS_REGULAR].contains(&' '));
        assert!(used[&FontKey::SANS_BOLD].contains(&' '));
    }
}
