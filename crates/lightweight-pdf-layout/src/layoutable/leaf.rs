//! Leaf `Layoutable` impls: `Text`, `Spacer`, `Line`, `Rect`. None of these
//! have children of their own to recurse into.

use super::shared::{line_height_pt, push_warning, resolve_auto_size, resolve_bound, size_with_defaults, wrap_children, EPS};
use super::{LayoutCtx, LayoutResult, Layoutable};
use crate::geometry::{Constraints, Rect, Size};
use crate::render_node::RenderNode;
use crate::text::{
    hyphenated_content, join_wrapped_lines, single_line_title, text_width_pt, wrap_spans, wrap_text, wrap_text_marking_breaks, LineBreak,
    RichLine,
};
use crate::warnings::{LayoutWarning, LayoutWarningKind};
use lightweight_pdf_core::{Align, Common, Element, Line, Overflow, Rect as RectElement, Spacer, Span, Text, TextStyle};

/// Threshold for the widow/orphan rule (Grundprinzip 9): a paragraph is
/// never split leaving fewer than `N` lines on either side of the break.
const WIDOW_ORPHAN_N: usize = 2;

/// How many lines of height `lh` fit within `area_height` (never more than
/// `available`) — the line-count budget shared by `Text::layout`'s
/// pagination split point and `layout_text_fixed_overflow`'s clip point.
fn max_lines_fitting(area_height: f32, lh: f32, available: usize) -> usize {
    (((area_height + EPS) / lh).floor().max(0.0) as usize).min(available)
}

/// How many of a paragraph's `total` lines go before the page break when
/// `fitting` of them have room; 0 moves the whole paragraph to the next page
/// (widow/orphan rule). With `force` moving it is no way out (see
/// `LayoutCtx::force_split`), so it is split wherever the space ends.
fn paragraph_split(total: usize, fitting: usize, force: bool) -> usize {
    let split_at = if total < 2 * WIDOW_ORPHAN_N || fitting < WIDOW_ORPHAN_N {
        // Short paragraph, or an orphan (too few lines before the break).
        0
    } else {
        // Widow: pull lines up so the remainder has >= N lines.
        fitting.min(total - WIDOW_ORPHAN_N)
    };
    if split_at == 0 && force {
        fitting.max(1)
    } else {
        split_at
    }
}

/// The least height at which laying `text` out places any of it: the whole
/// box if the widow/orphan rule never splits it, otherwise its first lines —
/// or just one if the split is forced.
/// `natural_height` is what `Text::measure` returned for the same width.
pub(super) fn text_min_unit(ctx: &LayoutCtx, text: &Text, width: f32, natural_height: f32) -> f32 {
    if text.common.height.is_some() {
        return natural_height;
    }
    let inner_width = (width - 2.0 * text.common.padding).max(0.0);
    let heights: Vec<f32> = match &text.spans {
        Some(spans) => wrap_spans(ctx.resolver, spans, inner_width).iter().map(|l| l.height).collect(),
        None => {
            let lines = wrap_text(ctx.resolver, &text.style, &hyphenated_content(text), inner_width).len();
            vec![line_height_pt(&text.style); lines]
        }
    };
    if ctx.force_split {
        heights.first().copied().unwrap_or(0.0) + 2.0 * text.common.padding
    } else if heights.len() < 2 * WIDOW_ORPHAN_N {
        natural_height
    } else {
        heights[..WIDOW_ORPHAN_N].iter().sum::<f32>() + 2.0 * text.common.padding
    }
}

/// `wrap_text_marking_breaks`'s two parallel `Vec`s, bundled so they travel
/// together as a single parameter through `Text::layout`'s split/overflow
/// helpers instead of two.
struct WrappedLines {
    lines: Vec<String>,
    breaks: Vec<LineBreak>,
}

impl WrappedLines {
    fn len(&self) -> usize {
        self.lines.len()
    }
}

/// `Text`'s link/bookmark-related fields, bundled for the same reason as
/// `WrappedLines`: one parameter through the split/overflow helpers
/// instead of four, all cloned together at each `Text::layout` exit
/// point.
struct TextLinks {
    url: Option<String>,
    anchor: Option<String>,
    link_to: Option<String>,
    outline_level: Option<u8>,
    outline_title: Option<String>,
}

impl TextLinks {
    fn from(text: &Text) -> Self {
        TextLinks {
            url: text.url.clone(),
            anchor: text.anchor.clone(),
            link_to: text.link_to.clone(),
            outline_level: text.outline_level,
            outline_title: text.outline_level.map(|_| single_line_title(&text.content)),
        }
    }
}

fn text_lines_node(area: Rect, style: TextStyle, wrapped: WrappedLines, lh: f32, links: TextLinks) -> RenderNode {
    let height = wrapped.lines.len() as f32 * lh;
    RenderNode::clipped(
        area,
        RenderNode::TextLines {
            area: Rect { height, ..area },
            style,
            lines: wrapped.lines,
            paragraph_end: wrapped.breaks.iter().map(|b| *b == LineBreak::Paragraph).collect(),
            line_height_pt: lh,
            url: links.url,
            anchor: links.anchor,
            link_to: links.link_to,
            outline_level: links.outline_level,
            outline_title: links.outline_title,
        },
    )
}

/// Draws `Text`'s own box (background, border, padding) around its laid-out
/// lines. A paragraph split across pages gets a box on each page.
fn with_text_box(result: LayoutResult, area: Rect, common: &Common) -> LayoutResult {
    if common.padding == 0.0 && common.background.is_none() && common.border.is_none() {
        return result;
    }
    match result {
        LayoutResult::Fit(node) => LayoutResult::Fit(wrap_children(area, area.height, common, vec![node])),
        LayoutResult::Split { current, remainder } => LayoutResult::Split {
            current: match current {
                RenderNode::Empty => RenderNode::Empty,
                node => wrap_children(area, node.height() + 2.0 * common.padding, common, vec![node]),
            },
            remainder,
        },
    }
}

impl Layoutable for Text {
    fn measure(&self, ctx: &LayoutCtx, constraints: Constraints) -> Size {
        let (bound_width, width) = resolve_bound(self.common.width, constraints.max_width, self.common.padding);
        let (text_width, text_height) = if let Some(spans) = &self.spans {
            let rich_lines = wrap_spans(ctx.resolver, spans, width);
            (
                rich_lines.iter().map(|l| rich_line_width(ctx.resolver, l)).fold(0.0f32, f32::max),
                rich_lines.iter().map(|l| l.height).sum(),
            )
        } else {
            let content = hyphenated_content(self);
            let lines = wrap_text(ctx.resolver, &self.style, &content, width);
            (
                lines
                    .iter()
                    .map(|l| text_width_pt(ctx.resolver, self.style.font, self.style.size, l))
                    .fold(0.0f32, f32::max),
                lines.len() as f32 * line_height_pt(&self.style),
            )
        };
        Size {
            width: self
                .common
                .width
                .unwrap_or((text_width + 2.0 * self.common.padding).min(bound_width)),
            height: resolve_auto_size(self.common.height, text_height, self.common.padding),
        }
    }

    fn layout(&self, ctx: &LayoutCtx, area: Rect, warnings: &mut Vec<LayoutWarning>, page: usize) -> LayoutResult {
        let inner = area.shrink(self.common.padding);
        let result = match &self.spans {
            Some(spans) => layout_rich_text(self, spans, ctx, inner, warnings, page),
            None => layout_plain_text(self, ctx, inner, warnings, page),
        };
        with_text_box(result, area, &self.common)
    }
}

fn layout_plain_text(text: &Text, ctx: &LayoutCtx, area: Rect, warnings: &mut Vec<LayoutWarning>, page: usize) -> LayoutResult {
    push_missing_glyph_warnings(ctx, &text.style, &text.content, warnings, page);
    let content = hyphenated_content(text);
    let (lines, breaks) = wrap_text_marking_breaks(ctx.resolver, &text.style, &content, area.width);
    let wrapped = WrappedLines { lines, breaks };
    let lh = line_height_pt(&text.style);
    let total_height = wrapped.len() as f32 * lh;

    if total_height <= area.height + EPS || wrapped.len() <= 1 {
        if total_height > area.height + EPS {
            push_warning(warnings, LayoutWarningKind::TextClipped, page, text_clipped_hint(&text.content));
        }
        return LayoutResult::Fit(text_lines_node(area, text.style, wrapped, lh, TextLinks::from(text)));
    }

    // An explicit, fixed `.height(...)` means this box's overflow is
    // governed by the `overflow` property (Grundprinzip 3: Clip/
    // Ellipsis), not by pagination — it must never turn into a
    // page-spanning `Split`. Only the ambient, pagination-provided
    // budget (no explicit height) may split.
    if text.common.height.is_some() {
        return LayoutResult::Fit(layout_text_fixed_overflow(text, ctx, area, wrapped, lh, warnings, page));
    }

    let fitting = max_lines_fitting(area.height, lh, wrapped.len());
    let split_at = paragraph_split(wrapped.len(), fitting, ctx.force_split);
    if split_at == 0 {
        return LayoutResult::Split {
            current: RenderNode::Empty,
            remainder: Element::Text(text.clone()),
        };
    }
    if split_at > fitting {
        // Forced: there is no room for even one line.
        push_warning(warnings, LayoutWarningKind::TextClipped, page, text_clipped_hint(&text.content));
    }

    let mut current_lines = wrapped;
    let remainder_lines = WrappedLines {
        lines: current_lines.lines.split_off(split_at),
        breaks: current_lines.breaks.split_off(split_at),
    };
    let current = text_lines_node(
        Rect {
            height: split_at as f32 * lh,
            ..area
        },
        text.style,
        current_lines,
        lh,
        TextLinks::from(text),
    );
    let mut remainder = text.clone();
    remainder.content = join_wrapped_lines(&remainder_lines.lines, &remainder_lines.breaks);
    // `current` (just above) already carries the original outline
    // entry — the remainder is a continuation of the same paragraph,
    // not a second heading, so it must not register its own bookmark.
    remainder.outline_level = None;
    LayoutResult::Split {
        current,
        remainder: Element::Text(remainder),
    }
}

// ---------------------------------------------------------------------
// Text::rich(..) (issue #11) — mirrors the plain-text pagination
// structure above (fit / widow-orphan split / forced-atomic), just with
// a per-line height (`RichLine::height`, the tallest word's own) instead
// of one uniform `line_height_pt` for the whole paragraph. No
// Align::Justify, no url/anchor/link_to/outline_level support (V1 scope,
// see `Text::spans`' doc comment) and no Ellipsis on a fixed-height box
// (Clip only) — plain `Text` remains the only way to get those.
// ---------------------------------------------------------------------

fn rich_line_width(resolver: &dyn crate::font_resolver::FontResolver, line: &RichLine) -> f32 {
    let mut width = 0.0f32;
    for (i, word) in line.words.iter().enumerate() {
        if i > 0 && word.space_before {
            width += text_width_pt(resolver, word.style.font, word.style.size, " ");
        }
        width += text_width_pt(resolver, word.style.font, word.style.size, &word.text);
    }
    width
}

fn rich_text_lines_node(area: Rect, align: Align, lines: Vec<RichLine>) -> RenderNode {
    let height: f32 = lines.iter().map(|l| l.height).sum();
    RenderNode::clipped(
        area,
        RenderNode::RichTextLines {
            area: Rect { height, ..area },
            align,
            lines,
        },
    )
}

/// Rebuilds a `Vec<Span>` from wrapped lines that didn't fit on the
/// current page — the `Text::rich(..)` counterpart to plain `Text`'s
/// `join_wrapped_lines`. Adjacent words with the *same* style merge into one
/// `Span`; a style change always starts a new one.
fn rebuild_spans_from_lines(lines: &[RichLine]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for word in lines.iter().flat_map(|line| &line.words) {
        let space = if word.space_before && !spans.is_empty() { " " } else { "" };
        match spans.last_mut() {
            Some(last) if last.style == word.style => {
                last.text.push_str(space);
                last.text.push_str(&word.text);
            }
            _ => spans.push(Span::new(format!("{space}{}", word.text), word.style)),
        }
    }
    spans
}

fn layout_rich_text(
    text: &Text,
    spans: &[Span],
    ctx: &LayoutCtx,
    area: Rect,
    warnings: &mut Vec<LayoutWarning>,
    page: usize,
) -> LayoutResult {
    for span in spans {
        push_missing_glyph_warnings(ctx, &span.style, &span.text, warnings, page);
    }
    let rich_lines = wrap_spans(ctx.resolver, spans, area.width);
    let heights: Vec<f32> = rich_lines.iter().map(|l| l.height).collect();
    let total_height: f32 = heights.iter().sum();
    let n = rich_lines.len();

    if total_height <= area.height + EPS || n <= 1 {
        if total_height > area.height + EPS {
            push_warning(warnings, LayoutWarningKind::TextClipped, page, text_clipped_hint(&text.content));
        }
        return LayoutResult::Fit(rich_text_lines_node(area, text.style.align, rich_lines));
    }

    if text.common.height.is_some() {
        // No Ellipsis for rich text (V1 scope) — Clip only: keep as many
        // whole lines as fit, same "never split a fixed-height box"
        // invariant as plain Text's layout_text_fixed_overflow.
        let mut kept = Vec::new();
        let mut acc = 0.0f32;
        for line in rich_lines {
            if acc + line.height > area.height + EPS && !kept.is_empty() {
                break;
            }
            acc += line.height;
            kept.push(line);
        }
        if kept.len() < n {
            push_warning(warnings, LayoutWarningKind::TextClipped, page, text_clipped_hint(&text.content));
        }
        return LayoutResult::Fit(rich_text_lines_node(area, text.style.align, kept));
    }

    // Same widow/orphan rule as plain text (count-based, height-agnostic)
    // — only the fit budget itself (a running height sum instead of
    // `count * uniform_height`) differs.
    let mut fitting = 0;
    let mut acc = 0.0f32;
    for h in &heights {
        if acc + h > area.height + EPS {
            break;
        }
        acc += h;
        fitting += 1;
    }
    let split_at = paragraph_split(n, fitting, ctx.force_split);

    if split_at == 0 {
        return LayoutResult::Split {
            current: RenderNode::Empty,
            remainder: Element::Text(text.clone()),
        };
    }

    if split_at > fitting {
        // Forced: there is no room for even one line.
        push_warning(warnings, LayoutWarningKind::TextClipped, page, text_clipped_hint(&text.content));
    }

    let (current_lines, remainder_lines) = rich_lines.split_at(split_at);
    let current_height: f32 = current_lines.iter().map(|l| l.height).sum();
    let current = rich_text_lines_node(
        Rect {
            height: current_height,
            ..area
        },
        text.style.align,
        current_lines.to_vec(),
    );

    let mut remainder = text.clone();
    remainder.spans = Some(Box::new(rebuild_spans_from_lines(remainder_lines)));
    LayoutResult::Split {
        current,
        remainder: Element::Text(remainder),
    }
}

/// Overflow handling for an explicitly, fixed-size text box (Grundprinzip
/// 3): `Clip` drops lines that don't fit, `Ellipsis` truncates the last
/// visible line with a trailing "…" (single-line use case: a long label in
/// a narrow, fixed column). Free function (not an inherent impl) because
/// `Text` is defined in `lightweight-pdf-core`, outside this crate.
fn layout_text_fixed_overflow(
    text: &Text,
    ctx: &LayoutCtx,
    area: Rect,
    wrapped: WrappedLines,
    lh: f32,
    warnings: &mut Vec<LayoutWarning>,
    page: usize,
) -> RenderNode {
    let max_lines = max_lines_fitting(area.height, lh, wrapped.len());
    if max_lines >= wrapped.len() {
        return text_lines_node(area, text.style, wrapped, lh, TextLinks::from(text));
    }
    push_warning(warnings, LayoutWarningKind::TextClipped, page, text_clipped_hint(&text.content));
    let take = if text.common.overflow == Overflow::Ellipsis {
        max_lines.max(1).min(wrapped.len())
    } else {
        max_lines
    };
    let mut kept: Vec<String> = wrapped.lines.into_iter().take(take).collect();
    let mut kept_breaks: Vec<LineBreak> = wrapped.breaks.into_iter().take(take).collect();
    if text.common.overflow == Overflow::Ellipsis {
        if let Some(last) = kept.last_mut() {
            *last = fit_with_ellipsis(ctx, &text.style, last, area.width);
        }
        // An ellipsis-truncated line is never stretched, regardless of
        // whether it happened to be its paragraph's real last line.
        if let Some(last) = kept_breaks.last_mut() {
            *last = LineBreak::Paragraph;
        }
    }
    text_lines_node(
        area,
        text.style,
        WrappedLines {
            lines: kept,
            breaks: kept_breaks,
        },
        lh,
        TextLinks::from(text),
    )
}

/// Trims `line` character by character (from the end) until `line + "…"`
/// fits `max_width`, then appends the ellipsis.
fn fit_with_ellipsis(ctx: &LayoutCtx, style: &TextStyle, line: &str, max_width: f32) -> String {
    let mut chars: Vec<char> = line.chars().collect();
    loop {
        let candidate: String = chars.iter().collect::<String>() + "…";
        if text_width_pt(ctx.resolver, style.font, style.size, &candidate) <= max_width || chars.is_empty() {
            return candidate;
        }
        chars.pop();
    }
}

/// The `element_hint` used for both `Text::layout`'s and
/// `layout_text_fixed_overflow`'s `TextClipped` warning.
/// Emits `LayoutWarningKind::MissingGlyph` for every character in `content`
/// the resolved font has no glyph for — deduplicated per (`ch`, `font`)
/// against everything already in `warnings`, not per occurrence (a
/// document-wide repeated character/font miss would otherwise drown the
/// diagnosis in noise).
fn push_missing_glyph_warnings(ctx: &LayoutCtx, style: &TextStyle, content: &str, warnings: &mut Vec<LayoutWarning>, page: usize) {
    let metrics = ctx.resolver.metrics(style.font);
    for ch in content.chars() {
        // Never drawn: separators and line breaks (see `text::wrap_text`).
        if matches!(ch, ' ' | '\n' | '\r' | '\t') || metrics.has_glyph(ch) {
            continue;
        }
        let kind = LayoutWarningKind::MissingGlyph { ch, font: style.font };
        if !warnings.iter().any(|w| w.kind == kind) {
            push_warning(warnings, kind, page, format!("missing glyph for {ch:?}"));
        }
    }
}

fn text_clipped_hint(content: &str) -> String {
    format!("Text \"{}\"", truncate_hint(content))
}

fn truncate_hint(s: &str) -> String {
    match s.char_indices().nth(24) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s.to_string(),
    }
}

// ---------------------------------------------------------------------
// Spacer (special-cased by Row/Column before generic dispatch — the axis
// a Spacer consumes depends on its parent, which a standalone measure/
// layout call cannot know).
// ---------------------------------------------------------------------

impl Layoutable for Spacer {
    fn measure(&self, _ctx: &LayoutCtx, _constraints: Constraints) -> Size {
        Size {
            width: self.size,
            height: self.size,
        }
    }

    fn layout(&self, _ctx: &LayoutCtx, _area: Rect, _warnings: &mut Vec<LayoutWarning>, _page: usize) -> LayoutResult {
        LayoutResult::Fit(RenderNode::Empty)
    }
}

// ---------------------------------------------------------------------
// Line
// ---------------------------------------------------------------------

impl Layoutable for Line {
    fn measure(&self, _ctx: &LayoutCtx, constraints: Constraints) -> Size {
        size_with_defaults(&self.common, constraints, self.thickness)
    }

    fn layout(&self, _ctx: &LayoutCtx, area: Rect, warnings: &mut Vec<LayoutWarning>, page: usize) -> LayoutResult {
        if self.thickness > area.height + EPS {
            push_warning(warnings, LayoutWarningKind::ContentOverflow, page, "Line");
        }
        let y_mid = area.y + (self.thickness / 2.0).min(area.height);
        let node = RenderNode::Line {
            x1: area.x,
            y1: y_mid,
            x2: area.x + area.width,
            y2: y_mid,
            thickness: self.thickness,
            color: self.color,
        };
        LayoutResult::Fit(RenderNode::clipped(area, node))
    }
}

// ---------------------------------------------------------------------
// Rect
// ---------------------------------------------------------------------

impl Layoutable for RectElement {
    fn measure(&self, _ctx: &LayoutCtx, constraints: Constraints) -> Size {
        size_with_defaults(&self.common, constraints, 0.0)
    }

    fn layout(&self, _ctx: &LayoutCtx, area: Rect, _warnings: &mut Vec<LayoutWarning>, _page: usize) -> LayoutResult {
        let node = RenderNode::Rect {
            area,
            background: self.common.background,
            border: self.common.border,
            corner_radius: self.common.corner_radius,
        };
        LayoutResult::Fit(RenderNode::clipped(area, node))
    }
}
