//! Greedy word-boundary wrapping with a hard-break fallback for tokens
//! wider than the available width (`plan/05-overflow-and-robustness.md`
//! Grundprinzip 2), plus soft-hyphen-aware breaking (issue #13, Stage 1):
//! a word may carry U+00AD marks for where it's allowed to break — used
//! if wrapping needs it, stripped invisibly if not. Stage 2 (automatic,
//! dictionary-driven hyphenation) lives in the feature-gated `hyphenate`
//! module and works by inserting these same U+00AD marks before a word
//! ever reaches this file.

use crate::font_resolver::FontResolver;
use lightweight_pdf_core::{FontKey, Span, Text, TextStyle};
use std::borrow::Cow;
use std::collections::VecDeque;

/// Marks an optional break point within a word: rendered as a visible
/// `-` if a line actually breaks there, invisible (stripped) otherwise.
const SOFT_HYPHEN: char = '\u{00AD}';

/// `text.hyphenate` (issue #13, Stage 2), applied if set and the
/// `hyphenation` feature is compiled in. Without the feature, a `Text`
/// with `.hyphenate(..)` set falls back to Stage 1 only (whatever soft
/// hyphens the author placed by hand) — documented on `Text::hyphenate`
/// itself, since skipping automatic hyphenation only changes where a
/// line wraps, never what the text says.
pub fn hyphenated_content(text: &Text) -> Cow<'_, str> {
    #[cfg(feature = "hyphenation")]
    if let Some(lang) = text.hyphenate {
        return Cow::Owned(crate::hyphenate::auto_hyphenate(&text.content, lang));
    }
    Cow::Borrowed(&text.content)
}

pub fn text_width_pt(resolver: &dyn FontResolver, font: FontKey, size: f32, text: &str) -> f32 {
    let m = resolver.metrics(font);
    text.chars().map(|c| m.advance(c)).sum::<f32>() / 1000.0 * size
}

/// `text_width_pt` for a `TextStyle`'s font/size — the `style.font,
/// style.size` pair otherwise repeats at every measurement call site below.
fn styled_width_pt(resolver: &dyn FontResolver, style: &TextStyle, text: &str) -> f32 {
    text_width_pt(resolver, style.font, style.size, text)
}

/// Slack for the "does it still fit" comparisons: a box sized to exactly the
/// width of its text (shrink-to-fit, plus and minus padding) must not wrap
/// because of float rounding.
const WRAP_EPS: f32 = 0.01;

/// What the source text had where a wrapped line ends — needed to put the
/// lines left over after a page break back together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineBreak {
    /// The last line of a `\n`-separated paragraph.
    Paragraph,
    /// Wrapped at a space between two words.
    Space,
    /// Wrapped at a soft hyphen; the line ends in a visible `-` that is not
    /// part of the source text.
    SoftHyphen,
    /// Wrapped inside a word that has no break point.
    Hard,
}

/// Puts wrapped lines back together so that wrapping the result again at the
/// same width gives the same lines.
pub fn join_wrapped_lines(lines: &[String], breaks: &[LineBreak]) -> String {
    let mut out = String::new();
    for (i, (line, line_break)) in lines.iter().zip(breaks).enumerate() {
        if i + 1 == lines.len() {
            out.push_str(line);
            break;
        }
        match line_break {
            LineBreak::Paragraph => {
                out.push_str(line);
                out.push('\n');
            }
            LineBreak::Space => {
                out.push_str(line);
                out.push(' ');
            }
            LineBreak::SoftHyphen => {
                out.push_str(line.strip_suffix('-').unwrap_or(line));
                out.push(SOFT_HYPHEN);
            }
            LineBreak::Hard => out.push_str(line),
        }
    }
    out
}

/// `content` as a single line without its layout hints: the title a heading
/// gets as a bookmark and in a table of contents, however its own lines wrap.
pub fn single_line_title(content: &str) -> String {
    let words: Vec<String> = content
        .split([' ', '\n', '\r', '\t'])
        .map(strip_soft_hyphens)
        .filter(|w| !w.is_empty())
        .collect();
    words.join(" ")
}

/// `\r\n` and `\r` count as `\n`, a tab as a space — fonts have no glyph for
/// any of them.
fn normalize_control_whitespace(text: &str) -> Cow<'_, str> {
    if !text.contains(['\r', '\t']) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', " "))
}

/// Splits a single word into pieces that each fit `max_width`, breaking on
/// character boundaries as a last resort (never truncated, never drawn
/// past the edge).
fn hard_break_word(resolver: &dyn FontResolver, style: &TextStyle, word: &str, max_width: f32) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    for ch in word.chars() {
        let mut candidate = current.clone();
        candidate.push(ch);
        let w = styled_width_pt(resolver, style, &candidate);
        if w > max_width && !current.is_empty() {
            pieces.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() || pieces.is_empty() {
        pieces.push(current);
    }
    pieces
}

/// `word`, with every soft hyphen (U+00AD) removed — used whenever a word
/// is placed without breaking at one of them, since an unused soft hyphen
/// must never show up in the rendered/extracted text.
fn strip_soft_hyphens(word: &str) -> String {
    word.chars().filter(|&c| c != SOFT_HYPHEN).collect()
}

/// Finds the soft hyphen in `word` that lets the largest possible prefix
/// (rendered with a trailing visible `-`) fit within `max_width`, and
/// returns `(prefix_with_hyphen, rest_of_word)` — `rest_of_word` keeps
/// its own remaining soft hyphens, in case it needs breaking again.
/// `None` if `word` has no soft hyphen, or not even its first segment
/// plus a hyphen fits.
fn break_at_soft_hyphen(resolver: &dyn FontResolver, style: &TextStyle, word: &str, max_width: f32) -> Option<(String, String)> {
    if !word.contains(SOFT_HYPHEN) {
        return None;
    }
    let segments: Vec<&str> = word.split(SOFT_HYPHEN).collect();
    for split_at in (1..segments.len()).rev() {
        let candidate = format!("{}-", segments[..split_at].concat());
        if styled_width_pt(resolver, style, &candidate) <= max_width {
            let rest = segments[split_at..].join("\u{00AD}");
            return Some((candidate, rest));
        }
    }
    None
}

/// Starts a fresh line with `word` (which may still carry soft hyphens):
/// if it fits `max_width` whole, it becomes the line's only content so
/// far (soft hyphens stripped, unused); otherwise it's broken — at a
/// soft hyphen if one lets a prefix fit, falling back to a character-level
/// hard break otherwise — with all but the last piece pushed straight
/// into `lines` and the last piece (or, for a soft-hyphen break, the
/// requeued remainder) becoming the new line-in-progress. Shared by both
/// places `wrap_text` begins a line (the very first word of a paragraph,
/// and the word right after a line-full break).
fn start_line(
    resolver: &dyn FontResolver,
    style: &TextStyle,
    word: &str,
    max_width: f32,
    lines: &mut Vec<(String, LineBreak)>,
    queue: &mut VecDeque<String>,
) -> String {
    let stripped = strip_soft_hyphens(word);
    let w = styled_width_pt(resolver, style, &stripped);
    if w <= max_width {
        return stripped;
    }
    if let Some((prefix, rest)) = break_at_soft_hyphen(resolver, style, word, max_width) {
        lines.push((prefix, LineBreak::SoftHyphen));
        queue.push_front(rest);
        return String::new();
    }
    let mut pieces = hard_break_word(resolver, style, &stripped, max_width);
    // `hard_break_word` always returns at least one piece (it pushes
    // `current` unconditionally when `pieces` would otherwise be empty),
    // so popping the last one off can never actually hit the default.
    let last = pieces.pop().expect("hard_break_word always returns at least one piece");
    lines.extend(pieces.into_iter().map(|piece| (piece, LineBreak::Hard)));
    last
}

/// Wraps `text` to `max_width` points. Explicit `\n` in the source text
/// start a new paragraph/line unconditionally.
pub fn wrap_text(resolver: &dyn FontResolver, style: &TextStyle, text: &str, max_width: f32) -> Vec<String> {
    wrap_text_marking_breaks(resolver, style, text, max_width).0
}

/// `wrap_text`, plus a same-length [`LineBreak`] per line. `Paragraph` marks
/// the last line of its paragraph (the one a `Justify` renderer must leave
/// left-aligned, not stretched). A paragraph is a `\n`-separated segment of
/// `text`, same boundary `wrap_text` already breaks on.
pub fn wrap_text_marking_breaks(
    resolver: &dyn FontResolver,
    style: &TextStyle,
    text: &str,
    max_width: f32,
) -> (Vec<String>, Vec<LineBreak>) {
    let max_width = max_width.max(0.0) + WRAP_EPS;
    let text = normalize_control_whitespace(text);
    let mut lines: Vec<(String, LineBreak)> = Vec::new();
    for paragraph in text.split('\n') {
        let mut queue: VecDeque<String> = paragraph.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect();
        if queue.is_empty() {
            lines.push((String::new(), LineBreak::Paragraph));
        } else {
            let mut current = String::new();
            while let Some(word) = queue.pop_front() {
                if current.is_empty() {
                    current = start_line(resolver, style, &word, max_width, &mut lines, &mut queue);
                    continue;
                }
                let stripped = strip_soft_hyphens(&word);
                let candidate = format!("{current} {stripped}");
                if styled_width_pt(resolver, style, &candidate) <= max_width {
                    current = candidate;
                    continue;
                }
                // Doesn't fit appended whole — try breaking `word` at a
                // soft hyphen to fill the current line's remaining space
                // instead of deferring it whole to the next line (the
                // narrow-column "große Löcher" case issue #13 is about).
                let space_w = styled_width_pt(resolver, style, " ");
                let remaining = (max_width - styled_width_pt(resolver, style, &current) - space_w).max(0.0);
                if let Some((prefix, rest)) = break_at_soft_hyphen(resolver, style, &word, remaining) {
                    lines.push((format!("{current} {prefix}"), LineBreak::SoftHyphen));
                    current = String::new();
                    queue.push_front(rest);
                } else {
                    lines.push((std::mem::take(&mut current), LineBreak::Space));
                    queue.push_front(word);
                }
            }
            lines.push((current, LineBreak::Paragraph));
        }
    }
    lines.into_iter().unzip()
}

// ---------------------------------------------------------------------
// Inline spans (`Text::rich(..)`, issue #11): the same greedy
// word-boundary wrapping as `wrap_text` above, generalized to a sequence
// of independently-styled words instead of one style for the whole
// paragraph. No `\n` paragraph-break support here (unlike `wrap_text`) —
// rich text is scoped to a single paragraph in V1; plain `Text` remains
// the way to get multi-paragraph text.
// ---------------------------------------------------------------------

/// One word (or the part of a word within one span) plus the style it should
/// be drawn in — the unit `wrap_spans` arranges into `RichLine`s.
#[derive(Clone, Debug)]
pub struct StyledWord {
    pub text: String,
    pub style: TextStyle,
    /// The source text has whitespace before this word. `false` for a word
    /// that continues the previous one, such as a comma in the span after a
    /// bold amount. The first word of a line is drawn without the space.
    pub space_before: bool,
}

/// One wrapped line of a `Text::rich(..)` paragraph. `height` is
/// `size * line_height` of the line's *tallest* word (not a fixed,
/// whole-paragraph value like plain `Text`'s `line_height_pt`);
/// `ascent_pt` is that same tallest word's ascent, in points — every word
/// on the line shares this one baseline reference regardless of its own
/// size, which is what keeps mixed sizes visually aligned on one baseline
/// instead of each hanging from its own.
#[derive(Clone, Debug)]
pub struct RichLine {
    pub words: Vec<StyledWord>,
    pub height: f32,
    pub ascent_pt: f32,
}

/// Splits the spans into words, each a run of `StyledWord`s with no
/// whitespace between them: a style change alone is not a break point.
fn split_spans_into_words(spans: &[Span]) -> Vec<Vec<StyledWord>> {
    let mut words: Vec<Vec<StyledWord>> = Vec::new();
    let mut space_before = false;
    for span in spans {
        let mut rest = span.text.as_str();
        while !rest.is_empty() {
            let trimmed = rest.trim_start_matches(is_word_separator);
            space_before |= trimmed.len() < rest.len();
            let end = trimmed.find(is_word_separator).unwrap_or(trimmed.len());
            let (text, tail) = trimmed.split_at(end);
            rest = tail;
            if text.is_empty() {
                continue;
            }
            let part = StyledWord {
                text: text.to_string(),
                style: span.style,
                space_before,
            };
            match words.last_mut() {
                Some(word) if !space_before => word.push(part),
                _ => words.push(vec![part]),
            }
            space_before = false;
        }
    }
    words
}

/// Rich text is a single paragraph, so a line break or tab in a span is just
/// whitespace. A no-break space is not a separator.
fn is_word_separator(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r')
}

/// Breaks a word wider than `max_width` character by character into lines —
/// `hard_break_word`'s generalization to a word made of several styles.
fn hard_break_styled_word(resolver: &dyn FontResolver, word: Vec<StyledWord>, max_width: f32) -> Vec<Vec<StyledWord>> {
    let mut lines = Vec::new();
    let mut line: Vec<StyledWord> = Vec::new();
    let mut line_width = 0.0f32;
    for part in word {
        let mut piece = StyledWord {
            text: String::new(),
            ..part
        };
        for ch in part.text.chars() {
            let ch_width = text_width_pt(resolver, part.style.font, part.style.size, ch.encode_utf8(&mut [0; 4]));
            if line_width + ch_width > max_width && !(line.is_empty() && piece.text.is_empty()) {
                let rest = StyledWord {
                    text: String::new(),
                    style: part.style,
                    space_before: false,
                };
                let full = std::mem::replace(&mut piece, rest);
                if full.text.is_empty() {
                    piece.space_before = full.space_before;
                } else {
                    line.push(full);
                }
                lines.push(std::mem::take(&mut line));
                line_width = 0.0;
            }
            piece.text.push(ch);
            line_width += ch_width;
        }
        line.push(piece);
    }
    lines.push(line);
    lines
}

pub fn wrap_spans(resolver: &dyn FontResolver, spans: &[Span], max_width: f32) -> Vec<RichLine> {
    let max_width = max_width.max(0.0) + WRAP_EPS;

    let mut lines: Vec<Vec<StyledWord>> = Vec::new();
    let mut current: Vec<StyledWord> = Vec::new();
    let mut current_width = 0.0f32;

    for word in split_spans_into_words(spans) {
        let width_of = |parts: &[StyledWord]| -> f32 { parts.iter().map(|p| styled_width_pt(resolver, &p.style, &p.text)).sum() };
        let word_width = width_of(&word);
        let gap = styled_width_pt(resolver, &word[0].style, " ");

        if !current.is_empty() && current_width + gap + word_width > max_width {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current_width += gap + word_width;
            current.extend(word);
        } else if word_width > max_width {
            lines.extend(hard_break_styled_word(resolver, word, max_width));
            // The last piece stays open for the next word.
            current = lines.pop().unwrap_or_default();
            current_width = width_of(&current);
        } else {
            current_width = word_width;
            current = word;
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }

    let fallback_style = spans.first().map(|s| s.style).unwrap_or_default();
    lines
        .into_iter()
        .map(|words| {
            let (height, ascent_pt) = words
                .iter()
                .map(|word| word.style)
                .fold(None, |acc: Option<(f32, f32)>, style| {
                    let m = resolver.metrics(style.font);
                    let line_h = style.size * style.line_height;
                    let ascent = m.ascent() / 1000.0 * style.size;
                    Some(match acc {
                        Some((h, a)) => (h.max(line_h), a.max(ascent)),
                        None => (line_h, ascent),
                    })
                })
                .unwrap_or_else(|| {
                    let m = resolver.metrics(fallback_style.font);
                    (
                        fallback_style.size * fallback_style.line_height,
                        m.ascent() / 1000.0 * fallback_style.size,
                    )
                });
            RichLine { words, height, ascent_pt }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedMetrics;
    impl crate::font_resolver::FontMetrics for FixedMetrics {
        fn advance(&self, ch: char) -> f32 {
            if ch == ' ' {
                300.0
            } else {
                600.0
            }
        }
        fn ascent(&self) -> f32 {
            800.0
        }
        fn descent(&self) -> f32 {
            -200.0
        }
    }
    struct FixedResolver;
    impl FontResolver for FixedResolver {
        fn metrics(&self, _key: FontKey) -> &dyn crate::font_resolver::FontMetrics {
            &FixedMetrics
        }
    }

    #[test]
    fn wraps_on_word_boundaries() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        // Each char = 6pt at size 10 (600/1000*10). "AAAA BBBB" at width 30
        // -> "AAAA" is 24pt, fits; adding " BBBB" would be way over.
        let lines = wrap_text(&FixedResolver, &style, "AAAA BBBB", 30.0);
        assert_eq!(lines, vec!["AAAA".to_string(), "BBBB".to_string()]);
    }

    #[test]
    fn hard_breaks_a_single_too_wide_token() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        // A single 10-char token, each char 6pt, max width 18pt -> 3 chars/line.
        let lines = wrap_text(&FixedResolver, &style, "ABCDEFGHIJ", 18.0);
        assert_eq!(lines, vec!["ABC", "DEF", "GHI", "J"]);
    }

    #[test]
    fn respects_explicit_newlines() {
        let style = TextStyle::default();
        let lines = wrap_text(&FixedResolver, &style, "a\nb", 1000.0);
        assert_eq!(lines, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn soft_hyphen_breaks_a_word_and_renders_a_visible_hyphen() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        // "AAAABBBB" is 48pt whole; "AAAA-" is exactly 30pt, fits max_width.
        let lines = wrap_text(&FixedResolver, &style, "AAAA\u{AD}BBBB", 30.0);
        assert_eq!(lines, vec!["AAAA-".to_string(), "BBBB".to_string()]);
    }

    #[test]
    fn unused_soft_hyphen_disappears_from_the_output() {
        let style = TextStyle::default();
        // Plenty of width: the word never needs to break, so its soft
        // hyphen must not survive into the wrapped line.
        let lines = wrap_text(&FixedResolver, &style, "AB\u{AD}CD", 1000.0);
        assert_eq!(lines, vec!["ABCD".to_string()]);
    }

    #[test]
    fn soft_hyphen_fills_the_current_line_instead_of_moving_the_whole_word_down() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        // "X" (6pt) + " " (3pt) + "AAAABBBB" (48pt) = 57pt, over max_width
        // 39; but "X AAAA-" is exactly 39pt, so the hyphenated prefix
        // stays on the first line instead of a ragged gap.
        let lines = wrap_text(&FixedResolver, &style, "X AAAA\u{AD}BBBB", 39.0);
        assert_eq!(lines, vec!["X AAAA-".to_string(), "BBBB".to_string()]);
    }

    #[test]
    fn marks_only_the_last_line_of_each_paragraph() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        // Two paragraphs: "AAAA BBBB" wraps to 2 lines at width 30, "CCCC"
        // fits on one line by itself.
        let (lines, breaks) = wrap_text_marking_breaks(&FixedResolver, &style, "AAAA BBBB\nCCCC", 30.0);
        assert_eq!(lines, vec!["AAAA".to_string(), "BBBB".to_string(), "CCCC".to_string()]);
        assert_eq!(breaks, vec![LineBreak::Space, LineBreak::Paragraph, LineBreak::Paragraph]);
    }

    #[test]
    fn empty_paragraph_counts_as_its_own_last_line() {
        let style = TextStyle::default();
        let (lines, breaks) = wrap_text_marking_breaks(&FixedResolver, &style, "a\n\nb", 1000.0);
        assert_eq!(lines, vec!["a".to_string(), String::new(), "b".to_string()]);
        assert_eq!(breaks, vec![LineBreak::Paragraph; 3]);
    }

    #[test]
    fn joined_lines_wrap_to_the_same_lines_again() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        // Word wrap, paragraph break, empty line, soft hyphen, hard break.
        let text = "AAAA BBBB\n\nCC DDDD\nAAAA\u{AD}BBBB\nABCDEFGHIJ";
        let (lines, breaks) = wrap_text_marking_breaks(&FixedResolver, &style, text, 30.0);
        assert_eq!(join_wrapped_lines(&lines, &breaks), text);
        for start in 0..lines.len() {
            let rest = join_wrapped_lines(&lines[start..], &breaks[start..]);
            assert_eq!(wrap_text(&FixedResolver, &style, &rest, 30.0), lines[start..], "from line {start}");
        }
    }

    #[test]
    fn carriage_returns_and_tabs_never_reach_the_lines() {
        let style = TextStyle::default();
        let lines = wrap_text(&FixedResolver, &style, "a\r\nb\rc\td", 1000.0);
        assert_eq!(lines, vec!["a", "b", "c d"]);
    }

    fn line_words(line: &RichLine) -> Vec<&str> {
        line.words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn wrap_spans_breaks_across_span_boundaries() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        // Same width math as `wraps_on_word_boundaries`, just spread
        // across two spans instead of one string.
        let spans = vec![Span::new("AAAA", style), Span::new(" BBBB", style)];
        let lines = wrap_spans(&FixedResolver, &spans, 30.0);
        assert_eq!(lines.len(), 2);
        assert_eq!(line_words(&lines[0]), vec!["AAAA"]);
        assert_eq!(line_words(&lines[1]), vec!["BBBB"]);
    }

    #[test]
    fn wrap_spans_hard_breaks_a_single_too_wide_word_mid_span() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        let spans = vec![Span::new("ABCDEFGHIJ", style)];
        let lines = wrap_spans(&FixedResolver, &spans, 18.0);
        assert!(lines.len() > 1, "a word wider than max_width must hard-break onto multiple lines");
        assert_eq!(line_words(&lines[0]), vec!["ABC"]);
    }

    #[test]
    fn wrap_spans_adds_no_space_where_the_source_has_none() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        let bold = TextStyle {
            font: FontKey::SANS_BOLD,
            ..style
        };
        let spans = [
            Span::new("a: ", style),
            Span::new("100", bold),
            Span::new(", b (", style),
            Span::new("c", bold),
            Span::new(").", style),
        ];
        let lines = wrap_spans(&FixedResolver, &spans, 1000.0);
        assert_eq!(lines.len(), 1);
        let words: Vec<(&str, bool)> = lines[0].words.iter().map(|w| (w.text.as_str(), w.space_before)).collect();
        assert_eq!(
            words,
            vec![
                ("a:", false),
                ("100", true),
                (",", false),
                ("b", true),
                ("(", true),
                ("c", false),
                (").", false)
            ]
        );
        // "100," must not be torn apart at the style change: "a: 100" is 33pt
        // wide, "a: 100," 39pt.
        let lines = wrap_spans(&FixedResolver, &spans[..3], 35.0);
        assert_eq!(line_words(&lines[0]), vec!["a:"]);
        assert_eq!(line_words(&lines[1]), vec!["100", ",", "b"]);
    }

    #[test]
    fn wrap_spans_hard_breaks_a_word_made_of_two_styles() {
        let style = TextStyle {
            size: 10.0,
            ..Default::default()
        };
        let bold = TextStyle {
            font: FontKey::SANS_BOLD,
            ..style
        };
        let lines = wrap_spans(&FixedResolver, &[Span::new("ABCD", style), Span::new("EFGH", bold)], 18.0);
        let words: Vec<Vec<&str>> = lines.iter().map(line_words).collect();
        assert_eq!(words, vec![vec!["ABC"], vec!["D", "EF"], vec!["GH"]]);
    }

    #[test]
    fn wrap_spans_line_height_and_ascent_come_from_the_tallest_word() {
        let small = TextStyle {
            size: 10.0,
            line_height: 1.0,
            ..Default::default()
        };
        let big = TextStyle {
            size: 20.0,
            line_height: 1.0,
            ..Default::default()
        };
        let spans = vec![Span::new("a", small), Span::new(" B", big)];
        let lines = wrap_spans(&FixedResolver, &spans, 1000.0);
        assert_eq!(lines.len(), 1, "both words fit on one line");
        assert_eq!(
            lines[0].height, 20.0,
            "line height must come from the larger word, not the first one"
        );
        // FixedMetrics.ascent() == 800 (1000-upm units) -> 800/1000*20 = 16pt at size 20.
        assert_eq!(lines[0].ascent_pt, 16.0);
    }
}
