//! `List` layout (Phase 6): sugar over `Row`/`Column` — a fixed-width
//! marker column beside each item's content, stacked vertically. Reuses
//! Row/Column's existing measure/layout entirely rather than duplicating
//! that logic; see `lightweight_pdf_core::list` for why `List` is still its own
//! element (builder ergonomics) despite delegating like this.

use crate::geometry::{Constraints, Rect, Size};
use crate::layoutable::{measure_at_width, LayoutCtx, LayoutResult, Layoutable};
use crate::render_node::{RenderNode, StructRole};
use crate::warnings::LayoutWarning;
use lightweight_pdf_core::{Align, Column, Element, List, ListItem, Marker, Row, Text, TextStyle};

fn marker_text(marker: &Marker) -> String {
    match marker {
        Marker::Bullet => "\u{2022}".to_string(),
        Marker::Number(n) => format!("{n}."),
    }
}

/// The style of the first text in an item's content, which its marker takes
/// over: font, size and colour of a bullet or number follow the item.
fn first_text_style(element: &Element) -> Option<TextStyle> {
    match element {
        Element::Text(t) => Some(t.spans.as_ref().and_then(|spans| spans.first()).map_or(t.style, |span| span.style)),
        Element::Row(r) => r.children.iter().find_map(first_text_style),
        Element::Column(c) => c.children.iter().find_map(first_text_style),
        Element::List(l) => l.items.iter().find_map(|item| first_text_style(&item.content)),
        _ => None,
    }
}

/// One item as a `Row` of marker and content. Item content that has no
/// explicit width gets `flex(1.0)` so it fills the remaining row width
/// instead of shrink-wrapping to its own natural size
/// (`Element::common_mut`, added for exactly this).
fn item_row(list: &List, item: &ListItem) -> Row {
    let mut content = item.content.clone();
    if let Some(common) = content.common_mut() {
        if common.width.is_none() && common.flex.is_none() {
            common.flex = Some(1.0);
        }
    }
    let mut marker = Text::new(marker_text(&item.marker)).width(list.marker_width);
    marker.style = TextStyle {
        align: Align::End,
        ..first_text_style(&item.content).unwrap_or_default()
    };
    Row::new().gap(list.gap).child(marker).child(content)
}

/// Translates a `List` into an equivalent `Column` of `Row`s, one per item.
fn to_column(list: &List) -> Column {
    let mut col = Column::new().gap(list.gap);
    for item in &list.items {
        col = col.child(item_row(list, item));
    }
    col.common = list.common;
    col
}

/// The least height worth starting `list` with: its first item, or the whole
/// box if a fixed height keeps it from splitting.
pub(crate) fn list_min_unit(ctx: &LayoutCtx, list: &List, width: f32, natural_height: f32) -> f32 {
    match list.items.first() {
        Some(item) if list.common.height.is_none() => {
            let inner_width = (width - 2.0 * list.common.padding).max(0.0);
            let row = Element::Row(item_row(list, item));
            measure_at_width(ctx, &row, inner_width).height + 2.0 * list.common.padding
        }
        _ => natural_height,
    }
}

/// Tags each item row (issue #27): `to_column`'s `Row(marker, content)`
/// becomes `ListItem(ListItemLabel(marker), ListItemBody(content))` —
/// `marker`/`content` are already individually tagged (`Paragraph`, or
/// whatever their own element type resolves to) by the recursive
/// `Element::layout` dispatch; this just adds the list-specific layer
/// around them, same "some structural nesting, not maximally minimal"
/// trade-off as table cells.
fn tag_list_items(node: RenderNode) -> RenderNode {
    let RenderNode::Group {
        area,
        clip,
        background,
        border,
        corner_radius,
        children: rows,
    } = node
    else {
        return node;
    };
    let tagged_rows = rows
        .into_iter()
        .map(|row| {
            let RenderNode::Group {
                area: row_area,
                clip: row_clip,
                background: row_bg,
                border: row_border,
                corner_radius: row_cr,
                children: cells,
            } = row
            else {
                return row;
            };
            let roles = [StructRole::ListItemLabel, StructRole::ListItemBody];
            let tagged_cells = cells
                .into_iter()
                .zip(roles)
                .map(|(cell, role)| RenderNode::tagged(role, cell))
                .collect();
            RenderNode::tagged(
                StructRole::ListItem,
                RenderNode::Group {
                    area: row_area,
                    clip: row_clip,
                    background: row_bg,
                    border: row_border,
                    corner_radius: row_cr,
                    children: tagged_cells,
                },
            )
        })
        .collect();
    RenderNode::Group {
        area,
        clip,
        background,
        border,
        corner_radius,
        children: tagged_rows,
    }
}

impl Layoutable for List {
    fn measure(&self, ctx: &LayoutCtx, constraints: Constraints) -> Size {
        to_column(self).measure(ctx, constraints)
    }

    fn layout(&self, ctx: &LayoutCtx, area: Rect, warnings: &mut Vec<LayoutWarning>, page: usize) -> LayoutResult {
        match to_column(self).layout(ctx, area, warnings, page) {
            LayoutResult::Fit(node) => LayoutResult::Fit(tag_list_items(node)),
            // The page break falls between two items: a `Row` never splits,
            // so every row left over is a whole item.
            LayoutResult::Split { current, remainder } => {
                let rows_left = match &remainder {
                    Element::Column(rest) => rest.children.len(),
                    _ => 0,
                };
                let mut rest = self.clone();
                rest.items.drain(..self.items.len() - rows_left);
                LayoutResult::Split {
                    current: tag_list_items(current),
                    remainder: Element::List(rest),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font_resolver::{FontMetrics, FontResolver};
    use crate::render_node::RenderNode;
    use lightweight_pdf_core::{FontKey, Text as TextEl};

    struct FixedMetrics;
    impl FontMetrics for FixedMetrics {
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
        fn metrics(&self, _key: FontKey) -> &dyn FontMetrics {
            &FixedMetrics
        }
    }
    fn ctx() -> LayoutCtx<'static> {
        LayoutCtx::new(&FixedResolver)
    }

    #[test]
    fn bullet_and_numbered_items_get_distinct_markers() {
        let list = List::new()
            .bullet(TextEl::new("Erstens"))
            .numbered(TextEl::new("Zweitens"))
            .numbered(TextEl::new("Drittens"));
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 300.0,
        };
        let LayoutResult::Fit(node) = list.layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children: rows, .. } = node else {
            panic!("expected Group");
        };
        assert_eq!(rows.len(), 3);

        fn marker_of(row: &RenderNode) -> String {
            let RenderNode::Group { children: cells, .. } = row.untagged() else {
                panic!("expected row group")
            };
            let RenderNode::Group { children: wrap, .. } = cells[0].untagged() else {
                panic!("expected clip wrapper")
            };
            let RenderNode::TextLines { lines, .. } = &wrap[0] else {
                panic!("expected TextLines")
            };
            lines.join("")
        }
        assert_eq!(marker_of(&rows[0]), "\u{2022}");
        assert_eq!(marker_of(&rows[1]), "1.");
        assert_eq!(marker_of(&rows[2]), "2.");
    }

    fn list_of(n: usize) -> List {
        (0..n).fold(List::new().gap(0.0), |list, i| {
            list.numbered(TextEl::new(format!("item{i}")).size(10.0).line_height(1.0))
        })
    }

    #[test]
    fn a_list_longer_than_a_page_continues_on_the_next() {
        let mut list = list_of(7);
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 30.0,
        };
        let mut warnings = Vec::new();
        let mut items_per_page = Vec::new();
        loop {
            let (node, rest) = match list.layout(&ctx(), area, &mut warnings, 1) {
                LayoutResult::Fit(node) => (node, None),
                LayoutResult::Split {
                    current,
                    remainder: Element::List(rest),
                } => (current, Some(rest)),
                _ => panic!("a List continues as a List"),
            };
            let RenderNode::Group { children, .. } = node else {
                panic!("expected Group");
            };
            items_per_page.push(children.len());
            match rest {
                Some(rest) => list = rest,
                None => break,
            }
        }
        assert_eq!(items_per_page, vec![3, 3, 1]);
        assert!(matches!(list.items[0].marker, Marker::Number(7)), "numbering continues");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn list_starts_below_other_content_if_its_first_item_fits() {
        let children = vec![
            Element::from(TextEl::new("before").size(10.0).line_height(1.0)),
            Element::List(list_of(5)),
        ];
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 30.0,
        };
        let pages = crate::pagination::paginate_body(&children, area, &ctx(), &mut Vec::new());
        assert_eq!(pages.len(), 2, "2 items after the text, 3 on the next page");
    }

    #[test]
    fn marker_takes_the_style_of_its_item() {
        let style = TextStyle::new().size(8.0).font(FontKey::custom("brand"));
        let mut text = TextEl::new("x");
        text.style = style;
        let list = List::new()
            .bullet(Column::new().child(text))
            .bullet(lightweight_pdf_core::Spacer::new(5.0));
        let marker_style = |i: usize| match &item_row(&list, &list.items[i]).children[0] {
            Element::Text(marker) => marker.style,
            other => panic!("expected the marker Text, got {other:?}"),
        };
        assert_eq!(marker_style(0), style.align(Align::End));
        assert_eq!(marker_style(1), TextStyle::default().align(Align::End));
    }

    #[test]
    fn item_content_fills_remaining_row_width() {
        let list = List::new().bullet(TextEl::new("x"));
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 200.0,
            height: 100.0,
        };
        let LayoutResult::Fit(node) = list.layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children: rows, .. } = node else {
            panic!("expected Group");
        };
        let RenderNode::Group { children: cells, .. } = rows[0].untagged() else {
            panic!("expected row group")
        };
        let RenderNode::Group { area: content_area, .. } = cells[1].untagged() else {
            panic!("expected clip wrapper for content cell")
        };
        // marker_width (16) + row gap (6) = 22; content should claim the
        // rest of the 200pt row, not shrink to "x"'s own tiny width.
        assert!(
            content_area.width > 150.0,
            "expected content to fill remaining width, got {}",
            content_area.width
        );
    }
}
