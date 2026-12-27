//! `Table` layout (Phase 3, `plan/phases/phase-3-tables.md`): fixed/flex
//! column widths, cell content reuses the ordinary `Layoutable` machinery
//! (word-wrap included), row height auto-grows with the tallest cell
//! (Grundprinzip 5), a row is never split mid-row (atomic unit), the
//! header repeats on every continuation page.

use crate::geometry::{Constraints, Rect, Size};
use crate::layoutable::{
    clip_to_fixed_height, finish_fit, measure_at_width, push_warning, resolve_auto_size, resolve_bound, shrink_and_bound_height,
    wrap_children, LayoutCtx, LayoutResult, Layoutable,
};
use crate::render_node::{align_offset, RenderNode, StructRole};
use crate::warnings::{LayoutWarning, LayoutWarningKind};
use lightweight_pdf_core::{Color, ColumnWidth, Common, Element, Table, TableCell, TableColumn, VerticalAlign};

const EPS: f32 = 0.01;

/// Fixed columns keep their exact width; the leftover space is shared
/// proportionally among flex columns by weight (taffy `flex-grow`
/// analogy). The last flex column absorbs any float-rounding remainder so
/// the widths sum *exactly* to `available_width` (phase-3 DoD).
///
/// Fixed columns that leave no room (see [`fixed_columns_too_wide`]) give
/// way: every flex column gets an equal share of the table and the fixed ones
/// shrink proportionally into the rest, so no column is lost.
fn resolve_column_widths(columns: &[TableColumn], available_width: f32) -> Vec<f32> {
    let (mut fixed_total, mut flex_sum, mut flex_count) = (0.0f32, 0.0f32, 0usize);
    for c in columns {
        match c.width {
            ColumnWidth::Fixed(w) => fixed_total += w,
            ColumnWidth::Flex(w) => {
                flex_sum += w;
                flex_count += 1;
            }
        }
    }
    let too_wide = fixed_columns_too_wide(columns, available_width);
    let leftover = if too_wide {
        available_width * flex_count as f32 / columns.len() as f32
    } else {
        (available_width - fixed_total).max(0.0)
    };
    let fixed_scale = if too_wide {
        (available_width - leftover) / fixed_total
    } else {
        1.0
    };

    let mut widths = Vec::with_capacity(columns.len());
    let mut last_flex_idx = None;
    for (i, c) in columns.iter().enumerate() {
        match c.width {
            ColumnWidth::Fixed(w) => widths.push(w * fixed_scale),
            ColumnWidth::Flex(weight) => {
                widths.push(if flex_sum > 0.0 { leftover * (weight / flex_sum) } else { 0.0 });
                last_flex_idx = Some(i);
            }
        }
    }
    if let Some(i) = last_flex_idx {
        let sum: f32 = widths.iter().sum();
        widths[i] += available_width - sum;
    }
    widths
}

/// Whether the fixed columns are wider than the table, or fill it completely
/// although there are flex columns.
fn fixed_columns_too_wide(columns: &[TableColumn], available_width: f32) -> bool {
    let mut has_flex = false;
    let mut fixed_total = 0.0f32;
    for c in columns {
        match c.width {
            ColumnWidth::Fixed(w) => fixed_total += w,
            ColumnWidth::Flex(_) => has_flex = true,
        }
    }
    fixed_total > 0.0 && (fixed_total > available_width + EPS || (has_flex && fixed_total > available_width - EPS))
}

fn measure_row_height(ctx: &LayoutCtx, cells: &[TableCell], col_widths: &[f32], cell_padding: f32, min_height: f32) -> f32 {
    let mut max_h = min_height;
    let mut col_idx = 0;
    for cell in cells {
        if col_idx >= col_widths.len() {
            break;
        }
        let span = cell.colspan.max(1);
        let end_idx = (col_idx + span).min(col_widths.len());
        let total_w: f32 = col_widths[col_idx..end_idx].iter().sum();
        let padding = cell.padding.unwrap_or(cell_padding);
        let inner_w = (total_w - 2.0 * padding).max(0.0);
        let h = measure_at_width(ctx, &cell.element, inner_w).height + 2.0 * padding;
        max_h = max_h.max(h);
        col_idx = end_idx;
    }
    max_h
}

/// The header row's height, or `0.0` if the table has no header — shared
/// by `table_min_unit` and `Table::layout`.
fn header_row_height(ctx: &LayoutCtx, table: &Table, col_widths: &[f32]) -> f32 {
    table
        .header
        .as_ref()
        .map(|h| measure_row_height(ctx, h, col_widths, table.cell_padding, table.min_row_height.unwrap_or(0.0)))
        .unwrap_or(0.0)
}

/// The smallest worthwhile placement for a `Table` when there's already
/// other content on the page (used by `Column`'s "is it worth starting
/// here" check, mirroring `Text`'s per-line granularity instead of
/// treating a whole table as one atomic block): the header plus the first
/// block of rows, which a `rowspan` keeps together.
pub fn table_min_unit(ctx: &LayoutCtx, table: &Table, width: f32) -> f32 {
    let col_widths = resolve_column_widths(&table.columns, (width - 2.0 * table.common.padding).max(0.0));
    // Only the rows the first block can reach, not the whole table.
    let mut end = table.rows.len().min(1);
    let mut row = 0;
    while row < end {
        let reach = table.rows[row].iter().map(|cell| cell.rowspan).max().unwrap_or(1);
        end = end.max(row + reach).min(table.rows.len());
        row += 1;
    }
    header_row_height(ctx, table, &col_widths)
        + body_row_heights(ctx, table, &table.rows[..end], &col_widths).iter().sum::<f32>()
        + 2.0 * table.common.padding
}

/// Every body row's final height, `rowspan` cells included, for callers that
/// only measure.
fn body_row_heights(ctx: &LayoutCtx, table: &Table, rows: &[Vec<TableCell>], col_widths: &[f32]) -> Vec<f32> {
    // Dropped cells are reported once, by `Table::layout`.
    let (placements, _) = plan_grid(rows, table.columns.len(), &mut Vec::new(), 0);
    resolved_row_heights(ctx, table, &placements, rows.len(), col_widths)
}

fn resolved_row_heights(ctx: &LayoutCtx, table: &Table, placements: &[CellPlacement], num_rows: usize, col_widths: &[f32]) -> Vec<f32> {
    let min_height = table.min_row_height.unwrap_or(0.0);
    let mut heights = natural_row_heights(ctx, placements, num_rows, col_widths, table.cell_padding, min_height);
    apply_rowspan_deficits(ctx, placements, &mut heights, col_widths, table.cell_padding);
    heights
}

/// A cell's vertical alignment: cell beats column beats table (the same
/// precedence `align` follows), `Top` if none of them sets one.
fn resolve_vertical_align(table: &Table, col_idx: usize, cell: &TableCell) -> VerticalAlign {
    cell.vertical_align
        .or(table.columns[col_idx].vertical_align)
        .or(table.vertical_align)
        .unwrap_or_default()
}

/// Distance from the top of `available` at which `content` starts.
fn vertical_offset(align: VerticalAlign, available: f32, content: f32) -> f32 {
    let free = (available - content).max(0.0);
    match align {
        VerticalAlign::Top => 0.0,
        VerticalAlign::Middle => free / 2.0,
        VerticalAlign::Bottom => free,
    }
}

fn layout_row_cells(
    ctx: &LayoutCtx,
    table: &Table,
    cells: &[TableCell],
    col_widths: &[f32],
    row_area: Rect,
    warnings: &mut Vec<LayoutWarning>,
    page: usize,
) -> Vec<RenderNode> {
    let cell_padding = table.cell_padding;
    let mut nodes = Vec::with_capacity(cells.len());
    let mut cursor_x = row_area.x;
    let mut col_idx = 0;
    for cell in cells {
        if col_idx >= table.columns.len() {
            push_warning(
                warnings,
                LayoutWarningKind::TableRowOverflow,
                page,
                format!(
                    "table row has {} cell(s), table has {} column(s) — extra cells dropped",
                    cells.len(),
                    table.columns.len()
                ),
            );
            break;
        }
        let span = cell.colspan.max(1);
        let end_idx = (col_idx + span).min(table.columns.len());
        let total_w: f32 = col_widths[col_idx..end_idx].iter().sum();
        let col_align = cell.align.unwrap_or(table.columns[col_idx].align);
        let col_vert_align = resolve_vertical_align(table, col_idx, cell);
        let padding = cell.padding.unwrap_or(cell_padding);

        let inner_w = (total_w - 2.0 * padding).max(0.0);
        let content_h = (row_area.height - 2.0 * padding).max(0.0);
        let cell_size = measure_at_width(ctx, &cell.element, inner_w);
        let box_width = cell_size.width.min(inner_w).max(0.0);
        let box_height = cell_size.height.min(content_h).max(0.0);
        let x_offset = align_offset(col_align, inner_w, box_width);
        let y_offset = vertical_offset(col_vert_align, content_h, box_height);
        let cell_box = Rect {
            x: cursor_x,
            y: row_area.y,
            width: total_w,
            height: row_area.height,
        };
        let mut cell_children = Vec::new();
        if cell.background.is_some() || cell.border.is_some() {
            cell_children.push(RenderNode::Rect {
                area: cell_box,
                background: cell.background,
                border: cell.border,
                corner_radius: 0.0,
            });
        }
        let cell_area = Rect {
            x: cursor_x + padding + x_offset,
            y: row_area.y + padding + y_offset,
            width: box_width,
            height: box_height,
        };
        match cell.element.layout(ctx, cell_area, warnings, page) {
            LayoutResult::Fit(node) => cell_children.push(node),
            LayoutResult::Split { current, .. } => {
                cell_children.push(current);
            }
        }
        // Header cells only (issue #27) — `layout_row_cells` has exactly
        // one call site, `render_row`, which is itself only ever called
        // for the header row.
        nodes.push(RenderNode::tagged(
            StructRole::TableHeaderCell,
            RenderNode::Group {
                area: cell_box,
                clip: false,
                background: None,
                border: None,
                corner_radius: 0.0,
                children: cell_children,
            },
        ));
        cursor_x += total_w;
        col_idx = end_idx;
    }
    nodes
}

/// The per-row data that varies across `render_row` call sites (header vs.
/// data row vs. forced/oversized row), grouped so the function itself
/// doesn't need one positional `f32`/`Option<Color>` parameter per field.
struct RowRenderParams<'a> {
    cells: &'a [TableCell],
    y: f32,
    row_height: f32,
    background: Option<Color>,
}

fn render_row(
    ctx: &LayoutCtx,
    table: &Table,
    col_widths: &[f32],
    inner: &Rect,
    warnings: &mut Vec<LayoutWarning>,
    page: usize,
    row: RowRenderParams,
) -> RenderNode {
    let row_area = Rect {
        x: inner.x,
        y: inner.y + row.y,
        width: inner.width,
        height: row.row_height,
    };
    let nodes = layout_row_cells(ctx, table, row.cells, col_widths, row_area, warnings, page);
    RenderNode::tagged(
        StructRole::TableRow,
        RenderNode::Group {
            area: row_area,
            clip: true,
            background: row.background,
            border: None,
            corner_radius: 0.0,
            children: nodes,
        },
    )
}

// ---------------------------------------------------------------------
// rowspan: body rows only (the header repeats per page independently and
// stays on the simple per-row path above — a rowspan cell "hanging over"
// into a repeated header makes no sense). A `rowspan` cell blocks its
// column(s) for the rows below it; a row with no free cell for a given
// column simply omits a `TableCell` there (same convention as HTML
// `<tr>`/`<td>`). The page-break rule (`plan/02-elementcatalog-and-features.md`
// discussion for #14): a rowspan may never be split across a page boundary
// — the whole "block" of rows it covers moves to the next page together.
// ---------------------------------------------------------------------

/// One cell's resolved grid position, computed once per `Table::layout`
/// call by [`plan_grid`] and reused for both row-height accounting and
/// rendering.
struct CellPlacement<'a> {
    row: usize,
    col_start: usize,
    col_end: usize,
    cell: &'a TableCell,
}

/// Simulates column occupancy row by row: a cell with `rowspan > 1`
/// placed at row `r` blocks its column(s) through row `r + rowspan - 1`.
/// Returns every cell's resolved `(row, col_start, col_end)` and, per row,
/// whether it's a "continuation" row (some column still blocked by an
/// earlier row's `rowspan`) — a continuation row is never a legal
/// page-break point on its own; see [`atomic_blocks`].
fn plan_grid<'a>(
    rows: &'a [Vec<TableCell>],
    num_columns: usize,
    warnings: &mut Vec<LayoutWarning>,
    page: usize,
) -> (Vec<CellPlacement<'a>>, Vec<bool>) {
    // blocked_until[col] = column `col` is occupied by an earlier row's
    // rowspan for every row index strictly less than this value.
    let mut blocked_until = vec![0usize; num_columns];
    let mut placements = Vec::new();
    let mut is_continuation = Vec::with_capacity(rows.len());

    for (row_idx, row) in rows.iter().enumerate() {
        is_continuation.push((0..num_columns).any(|c| blocked_until[c] > row_idx));

        let mut col_idx = 0;
        for cell in row {
            while col_idx < num_columns && blocked_until[col_idx] > row_idx {
                col_idx += 1;
            }
            if col_idx >= num_columns {
                push_warning(
                    warnings,
                    LayoutWarningKind::TableRowOverflow,
                    page,
                    format!("table row {row_idx} has more cells than the table has free column(s) after rowspan — extra cells dropped"),
                );
                break;
            }
            let col_end = (col_idx + cell.colspan.max(1)).min(num_columns);
            let rowspan = cell.rowspan.max(1);
            if rowspan > 1 {
                for slot in blocked_until[col_idx..col_end].iter_mut() {
                    *slot = row_idx + rowspan;
                }
            }
            placements.push(CellPlacement {
                row: row_idx,
                col_start: col_idx,
                col_end,
                cell,
            });
            col_idx = col_end;
        }
    }
    (placements, is_continuation)
}

/// Each row's natural height from its own (non-`rowspan`-owning) cells —
/// `rowspan` cells are handled separately by [`apply_rowspan_deficits`],
/// since their content can spread across several rows.
fn natural_row_heights(
    ctx: &LayoutCtx,
    placements: &[CellPlacement],
    num_rows: usize,
    col_widths: &[f32],
    cell_padding: f32,
    min_height: f32,
) -> Vec<f32> {
    let mut heights = vec![min_height; num_rows];
    for p in placements {
        if p.cell.rowspan.max(1) > 1 {
            continue;
        }
        let padding = p.cell.padding.unwrap_or(cell_padding);
        let inner_w = (col_widths[p.col_start..p.col_end].iter().sum::<f32>() - 2.0 * padding).max(0.0);
        let h = measure_at_width(ctx, &p.cell.element, inner_w).height + 2.0 * padding;
        heights[p.row] = heights[p.row].max(h);
    }
    heights
}

/// If a `rowspan` cell's own content needs more height than the rows it
/// spans already provide, the shortfall is added to the *last* spanned
/// row — simple, predictable, and keeps every other row's height
/// undisturbed by a tall spanning cell.
fn apply_rowspan_deficits(ctx: &LayoutCtx, placements: &[CellPlacement], heights: &mut [f32], col_widths: &[f32], cell_padding: f32) {
    for p in placements {
        let span = p.cell.rowspan.max(1);
        if span <= 1 {
            continue;
        }
        let padding = p.cell.padding.unwrap_or(cell_padding);
        let inner_w = (col_widths[p.col_start..p.col_end].iter().sum::<f32>() - 2.0 * padding).max(0.0);
        let needed = measure_at_width(ctx, &p.cell.element, inner_w).height + 2.0 * padding;
        let end_row = (p.row + span).min(heights.len());
        let available: f32 = heights[p.row..end_row].iter().sum();
        if needed > available {
            if let Some(last) = heights[p.row..end_row].last_mut() {
                *last += needed - available;
            }
        }
    }
}

/// Groups row indices into maximal runs where every row after the first
/// is a continuation row of the one before it — the atomic units the
/// page-break loop in `Table::layout` treats as indivisible.
fn atomic_blocks(is_continuation: &[bool]) -> Vec<std::ops::Range<usize>> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < is_continuation.len() {
        let start = i;
        i += 1;
        while i < is_continuation.len() && is_continuation[i] {
            i += 1;
        }
        blocks.push(start..i);
    }
    blocks
}

/// Reduces a forced block's row heights to fit `budget`: rows keep their
/// natural height from the top until the budget runs out, everything
/// after collapses to zero — "clip the tail," the same read-order
/// priority a single oversized row already got before `rowspan` existed.
fn shrink_row_heights_to_fit(natural: &[f32], budget: f32) -> Vec<f32> {
    let mut remaining_budget = budget.max(0.0);
    natural
        .iter()
        .map(|&h| {
            let take = h.min(remaining_budget);
            remaining_budget -= take;
            take
        })
        .collect()
}

/// Everything a block's rendering needs that stays the same across every
/// cell/row in it — bundled so `render_cells_starting_at`/`render_block`
/// don't grow past clippy's argument-count limit.
struct TableRenderCtx<'a> {
    ctx: &'a LayoutCtx<'a>,
    table: &'a Table,
    col_widths: &'a [f32],
    placements: &'a [CellPlacement<'a>],
    page: usize,
}

/// Lays out every cell placed at `row_idx`, using `block_heights[local_row_idx..]`
/// for cells that reach beyond this single row (`rowspan > 1`) —
/// `block_heights` is local to the block currently being rendered
/// (already resolved to either natural or forced-page-clipped values by
/// the caller), not the table-wide array.
fn render_cells_starting_at(
    trc: &TableRenderCtx,
    row_area: &Rect,
    warnings: &mut Vec<LayoutWarning>,
    row_idx: usize,
    local_row_idx: usize,
    block_heights: &[f32],
) -> Vec<RenderNode> {
    let cell_padding = trc.table.cell_padding;
    let mut nodes = Vec::new();
    for p in trc.placements.iter().filter(|p| p.row == row_idx) {
        let span = p.cell.rowspan.max(1);
        let local_end = (local_row_idx + span).min(block_heights.len());
        let cell_h: f32 = block_heights[local_row_idx..local_end].iter().sum();
        let total_w: f32 = trc.col_widths[p.col_start..p.col_end].iter().sum();
        let col_align = p.cell.align.unwrap_or(trc.table.columns[p.col_start].align);
        let col_vert_align = resolve_vertical_align(trc.table, p.col_start, p.cell);
        let cursor_x = row_area.x + trc.col_widths[..p.col_start].iter().sum::<f32>();
        let padding = p.cell.padding.unwrap_or(cell_padding);

        let cell_box = Rect {
            x: cursor_x,
            y: row_area.y,
            width: total_w,
            height: cell_h,
        };
        // A cell's own background/border paints over its *whole* box
        // (not just the padded content area), and — precedence: cell
        // beats row beats column — over whatever the row's zebra stripe
        // already painted underneath it.
        let mut cell_children = Vec::new();
        if p.cell.background.is_some() || p.cell.border.is_some() {
            cell_children.push(RenderNode::Rect {
                area: cell_box,
                background: p.cell.background,
                border: p.cell.border,
                corner_radius: 0.0,
            });
        }

        let inner_w = (total_w - 2.0 * padding).max(0.0);
        let content_h = (cell_h - 2.0 * padding).max(0.0);
        let cell_size = measure_at_width(trc.ctx, &p.cell.element, inner_w);
        let box_width = cell_size.width.min(inner_w).max(0.0);
        let box_height = cell_size.height.min(content_h).max(0.0);
        let x_offset = align_offset(col_align, inner_w, box_width);
        let y_offset = vertical_offset(col_vert_align, content_h, box_height);
        let cell_area = Rect {
            x: cursor_x + padding + x_offset,
            y: row_area.y + padding + y_offset,
            width: box_width,
            height: box_height,
        };
        match p.cell.element.layout(trc.ctx, cell_area, warnings, trc.page) {
            LayoutResult::Fit(node) => cell_children.push(node),
            LayoutResult::Split { current, .. } => cell_children.push(current),
        }
        // Body cells only (issue #27) — this function is only ever
        // called for `self.rows`, never the header (see `render_row`).
        nodes.push(RenderNode::tagged(
            StructRole::TableCell,
            RenderNode::Group {
                area: cell_box,
                clip: false,
                background: None,
                border: None,
                corner_radius: 0.0,
                children: cell_children,
            },
        ));
    }
    nodes
}

/// Renders one atomic block (`block.len() == 1` for the overwhelmingly
/// common non-`rowspan` case — identical `RenderNode` shape to
/// `render_row` above, so existing single-row tests/output are
/// unaffected).
///
/// A `block.len() > 1` block wraps every row in one non-striped, clipping
/// outer `Group` (its area spans the whole block, so a `rowspan` cell
/// drawn from an earlier row is never clipped by a row boundary it
/// extends past) with each row's own stripe painted as a plain
/// background `Rect` child instead of the `Group.background` field.
fn render_block(
    trc: &TableRenderCtx,
    inner: &Rect,
    warnings: &mut Vec<LayoutWarning>,
    block: std::ops::Range<usize>,
    block_heights: &[f32], // one entry per row in `block`, in order
    block_top_y: f32,
    row_backgrounds: &[Option<Color>], // indexed by absolute row index
) -> RenderNode {
    if block.len() == 1 {
        let row_idx = block.start;
        let row_area = Rect {
            x: inner.x,
            y: inner.y + block_top_y,
            width: inner.width,
            height: block_heights[0],
        };
        let nodes = render_cells_starting_at(trc, &row_area, warnings, row_idx, 0, block_heights);
        return RenderNode::tagged(
            StructRole::TableRow,
            RenderNode::Group {
                area: row_area,
                clip: true,
                background: row_backgrounds[row_idx],
                border: None,
                corner_radius: 0.0,
                children: nodes,
            },
        );
    }

    let block_area = Rect {
        x: inner.x,
        y: inner.y + block_top_y,
        width: inner.width,
        height: block_heights.iter().sum(),
    };
    let mut children = Vec::new();
    let mut cursor_y = block_top_y;
    for (local_idx, row_idx) in block.clone().enumerate() {
        let row_h = block_heights[local_idx];
        let row_area = Rect {
            x: inner.x,
            y: inner.y + cursor_y,
            width: inner.width,
            height: row_h,
        };
        // Each visual row gets its own `TableRow` tag (issue #27), even
        // though a `rowspan` cell's content lives in an earlier row's
        // node: the per-row granularity needed for one `/TR` per row is
        // already present in this loop's structure.
        let mut row_children = Vec::new();
        if let Some(bg) = row_backgrounds[row_idx] {
            row_children.push(RenderNode::Rect {
                area: row_area,
                background: Some(bg),
                border: None,
                corner_radius: 0.0,
            });
        }
        row_children.extend(render_cells_starting_at(
            trc,
            &row_area,
            warnings,
            row_idx,
            local_idx,
            block_heights,
        ));
        children.push(RenderNode::tagged(
            StructRole::TableRow,
            RenderNode::Group {
                area: row_area,
                clip: false,
                background: None,
                border: None,
                corner_radius: 0.0,
                children: row_children,
            },
        ));
        cursor_y += row_h;
    }
    RenderNode::Group {
        area: block_area,
        clip: true,
        background: None,
        border: None,
        corner_radius: 0.0,
        children,
    }
}

impl Layoutable for Table {
    fn measure(&self, ctx: &LayoutCtx, constraints: Constraints) -> Size {
        let (width, inner_width) = resolve_bound(self.common.width, constraints.max_width, self.common.padding);
        let col_widths = resolve_column_widths(&self.columns, inner_width);
        let total = header_row_height(ctx, self, &col_widths) + body_row_heights(ctx, self, &self.rows, &col_widths).iter().sum::<f32>();
        Size {
            width,
            height: resolve_auto_size(self.common.height, total, self.common.padding),
        }
    }

    fn layout(&self, ctx: &LayoutCtx, area: Rect, warnings: &mut Vec<LayoutWarning>, page: usize) -> LayoutResult {
        let (inner, bound_height) = shrink_and_bound_height(area, self.common.height, self.common.padding);
        let col_widths = resolve_column_widths(&self.columns, inner.width);
        let header_height = header_row_height(ctx, self, &col_widths);
        if fixed_columns_too_wide(&self.columns, inner.width) && self.row_offset == 0 {
            push_warning(
                warnings,
                LayoutWarningKind::ContentOverflow,
                page,
                "fixed table columns wider than the table — columns narrowed to fit",
            );
        }

        let mut rendered = Vec::new();
        let mut cursor_y = 0.0f32;

        if let Some(header) = &self.header {
            rendered.push(render_row(
                ctx,
                self,
                &col_widths,
                &inner,
                warnings,
                page,
                RowRenderParams {
                    cells: header,
                    y: cursor_y,
                    row_height: header_height,
                    background: None,
                },
            ));
            cursor_y += header_height;
        }

        let (placements, is_continuation) = plan_grid(&self.rows, self.columns.len(), warnings, page);
        let row_heights = resolved_row_heights(ctx, self, &placements, self.rows.len(), &col_widths);
        let row_backgrounds: Vec<Option<Color>> = (0..self.rows.len())
            .map(|i| self.striped.filter(|_| (self.row_offset + i) % 2 == 1))
            .collect();
        let trc = TableRenderCtx {
            ctx,
            table: self,
            col_widths: &col_widths,
            placements: &placements,
            page,
        };

        for block in atomic_blocks(&is_continuation) {
            let block_height: f32 = row_heights[block.clone()].iter().sum();
            let remaining = (bound_height - cursor_y).max(0.0);

            if block_height <= remaining + EPS {
                rendered.push(render_block(
                    &trc,
                    &inner,
                    warnings,
                    block.clone(),
                    &row_heights[block.clone()],
                    cursor_y,
                    &row_backgrounds,
                ));
                cursor_y += block_height;
                continue;
            }

            if cursor_y <= header_height + EPS {
                // Only the header (or nothing) placed so far: this block
                // is atomic (a rowspan may never split across a page,
                // #14) and doesn't fit even a fresh page — force it,
                // clip from the bottom up, warn (Grundprinzip 7), then
                // move on.
                let forced_heights = shrink_row_heights_to_fit(&row_heights[block.clone()], remaining);
                rendered.push(render_block(
                    &trc,
                    &inner,
                    warnings,
                    block.clone(),
                    &forced_heights,
                    cursor_y,
                    &row_backgrounds,
                ));
                let start = self.row_offset + block.start;
                let end = self.row_offset + block.end - 1;
                let hint = if start == end {
                    format!("Table row {start} larger than one page")
                } else {
                    format!("Table rows {start}-{end} (rowspan) larger than one page")
                };
                push_warning(warnings, LayoutWarningKind::ForcedPageBreak, page, hint);
                cursor_y = bound_height;
                continue;
            }

            // Doesn't fit — move this block (and everything after it) to
            // a continuation page, which repeats the header. Never split
            // mid-block: that's exactly the invariant `atomic_blocks`
            // exists to protect.
            if let Some(fixed_height) = self.common.height {
                let overflow_hint = (!self.rows[block.start..].is_empty()).then_some("Table content exceeds its fixed height");
                return clip_to_fixed_height(area, fixed_height, &self.common, rendered, warnings, page, overflow_hint);
            }

            let remainder = Table {
                columns: self.columns.clone(),
                header: self.header.clone(),
                rows: self.rows[block.start..].to_vec(),
                striped: self.striped,
                cell_padding: self.cell_padding,
                row_offset: self.row_offset + block.start,
                min_row_height: self.min_row_height,
                vertical_align: self.vertical_align,
                common: Common {
                    height: None,
                    ..self.common
                },
            };
            let outer_height = cursor_y + 2.0 * self.common.padding;
            let current = wrap_children(area, outer_height, &self.common, rendered);
            return LayoutResult::Split {
                current,
                remainder: Element::Table(remainder),
            };
        }

        finish_fit(&self.common, area, cursor_y, rendered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warnings::LayoutWarningKind;
    use lightweight_pdf_core::{Align, Element, Text as TextEl};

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
    impl crate::font_resolver::FontResolver for FixedResolver {
        fn metrics(&self, _key: lightweight_pdf_core::FontKey) -> &dyn crate::font_resolver::FontMetrics {
            &FixedMetrics
        }
    }

    #[test]
    fn fixed_columns_that_leave_no_room_shrink_so_every_column_stays_visible() {
        let columns = [TableColumn::fixed(300.0), TableColumn::flex(1.0), TableColumn::fixed(150.0)];
        let widths = resolve_column_widths(&columns, 300.0);
        assert_eq!(widths, vec![400.0 / 3.0, 100.0, 200.0 / 3.0]);
        // Without a flex column the fixed ones shrink proportionally.
        let widths = resolve_column_widths(&[TableColumn::fixed(300.0), TableColumn::fixed(100.0)], 200.0);
        assert_eq!(widths, vec![150.0, 50.0]);
        // Columns that fit keep their width.
        let widths = resolve_column_widths(&columns, 500.0);
        assert_eq!(widths, vec![300.0, 50.0, 150.0]);

        let table = Table::new().columns(columns).rows(vec![vec!["a", "b", "c"]]);
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 100.0,
        };
        let mut warnings = Vec::new();
        table.layout(&LayoutCtx::new(&FixedResolver), area, &mut warnings, 1);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, LayoutWarningKind::ContentOverflow);
    }

    /// Five rows of one 10pt line each; a `rowspan` in the first column
    /// covers the first `span` of them.
    fn rowspan_table(span: usize) -> Table {
        let text = |s: &str| TextEl::new(s).size(10.0).line_height(1.0);
        let mut rows = vec![vec![TableCell::new(text("group")).rowspan(span), TableCell::new(text("wide text"))]];
        for i in 1..5 {
            let mut row = vec![TableCell::new(text("wide text"))];
            if i >= span {
                row.insert(0, TableCell::new(text("x")));
            }
            rows.push(row);
        }
        Table::new()
            .cell_padding(0.0)
            .columns([TableColumn::fixed(30.0), TableColumn::fixed(100.0)])
            .rows(rows)
    }

    #[test]
    fn measured_height_respects_columns_blocked_by_a_rowspan() {
        // Measured in the narrow first column, "wide text" would take 2 lines.
        let constraints = Constraints {
            max_width: 130.0,
            max_height: f32::INFINITY,
        };
        let size = rowspan_table(3).measure(&LayoutCtx::new(&FixedResolver), constraints);
        assert_eq!(size.height, 50.0);
    }

    #[test]
    fn a_rowspan_block_that_does_not_fit_below_other_content_moves_to_the_next_page() {
        let children = vec![
            Element::Rect(lightweight_pdf_core::Rect::new().height(40.0)),
            Element::Table(rowspan_table(4)),
        ];
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 130.0,
            height: 60.0,
        };
        let mut warnings = Vec::new();
        let pages = crate::pagination::paginate_body(&children, area, &LayoutCtx::new(&FixedResolver), &mut warnings);
        assert_eq!(pages.len(), 2);
        assert!(warnings.is_empty(), "nothing may be clipped: {warnings:?}");
    }

    #[test]
    fn a_padded_table_keeps_its_padding_when_it_splits() {
        let rows: Vec<Vec<Element>> = (0..10)
            .map(|i| vec![TextEl::new(format!("r{i}")).size(10.0).line_height(1.0).into()])
            .collect();
        let mut table = Table::new().columns([TableColumn::flex(1.0)]).cell_padding(0.0).rows(rows);
        table.common.padding = 10.0;
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 60.0,
        };
        let LayoutResult::Split { current, .. } = table.layout(&ctx(), area, &mut Vec::new(), 1) else {
            panic!("expected Split");
        };
        let RenderNode::Group { area: outer, children, .. } = current.untagged() else {
            panic!("expected Group");
        };
        // 4 rows of 10pt between 10pt of padding above and below.
        assert_eq!((children.len(), outer.height), (4, 60.0));
    }

    fn ctx() -> LayoutCtx<'static> {
        LayoutCtx::new(&FixedResolver)
    }

    fn row(cells: &[&str]) -> Vec<Element> {
        cells.iter().map(|c| Element::Text(TextEl::new(*c))).collect()
    }

    #[test]
    fn column_widths_sum_exactly_to_available_width() {
        let columns = vec![
            TableColumn::flex(1.0),
            TableColumn::fixed(37.3),
            TableColumn::flex(2.0),
            TableColumn::fixed(19.9),
        ];
        let widths = resolve_column_widths(&columns, 400.0);
        let sum: f32 = widths.iter().sum();
        assert!((sum - 400.0).abs() < 1e-3, "widths must sum exactly to available width, got {sum}");
        assert_eq!(widths[1], 37.3);
        assert_eq!(widths[3], 19.9);
    }

    #[test]
    fn header_repeats_and_all_rows_survive_a_page_split() {
        let table = Table::new()
            .columns([TableColumn::flex(1.0)])
            .header(["Beschreibung"])
            .rows((0..20).map(|i| row(&[Box::leak(format!("Zeile {i}").into_boxed_str())])));
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 200.0,
            height: 60.0, // room for header + a couple of rows only
        };
        let mut pages = Vec::new();
        let mut current = Element::Table(table);
        loop {
            match current.layout(&c, area, &mut warnings, pages.len() + 1) {
                LayoutResult::Fit(node) => {
                    pages.push(node);
                    break;
                }
                LayoutResult::Split { current: node, remainder } => {
                    pages.push(node);
                    current = remainder;
                }
            }
            if pages.len() > 100 {
                panic!("pagination did not terminate");
            }
        }
        assert!(pages.len() > 1, "expected the table to span multiple pages");

        // Every page (after the first) must repeat the header as its
        // first row, and every original data row must appear exactly
        // once across all pages, in order.
        let mut seen_rows = Vec::new();
        for page in &pages {
            let RenderNode::Group { children, .. } = page.untagged() else {
                panic!("expected a Group");
            };
            assert!(!children.is_empty(), "every page must render at least the header");
            for row_node in children {
                let RenderNode::Group { children: cells, .. } = row_node.untagged() else {
                    panic!("expected row Group");
                };
                let RenderNode::Group { children: cell_inner, .. } = cells[0].untagged() else {
                    panic!("expected cell Group");
                };
                let RenderNode::Group { children: text_wrap, .. } = cell_inner[0].untagged() else {
                    panic!("expected clipped text wrapper");
                };
                let RenderNode::TextLines { lines, .. } = &text_wrap[0] else {
                    panic!("expected TextLines");
                };
                seen_rows.push(lines.join(" "));
            }
        }
        let header_count = seen_rows.iter().filter(|s| *s == "Beschreibung").count();
        assert_eq!(header_count, pages.len(), "header must repeat on every page exactly once");
        let data_rows: Vec<_> = seen_rows.iter().filter(|s| *s != "Beschreibung").collect();
        assert_eq!(data_rows.len(), 20, "no row may be lost or duplicated across the split");
        for (i, row) in data_rows.iter().enumerate() {
            assert_eq!(*row, &format!("Zeile {i}"), "rows must stay in order");
        }
    }

    #[test]
    fn cell_hard_breaks_a_token_wider_than_the_column() {
        let table = Table::new().columns([TableColumn::fixed(30.0)]).rows([row(&["ABCDEFGHIJ"])]); // 10 chars * 6pt = 60pt, column inner width ~22pt
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 30.0,
            height: 200.0,
        };
        let LayoutResult::Fit(node) = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children, .. } = node.untagged() else {
            panic!("expected Group");
        };
        let RenderNode::Group { children: cells, .. } = children[0].untagged() else {
            panic!("expected row group");
        };
        let RenderNode::Group { children: cell_inner, .. } = cells[0].untagged() else {
            panic!("expected cell group");
        };
        let RenderNode::Group { children: text_wrap, .. } = cell_inner[0].untagged() else {
            panic!("expected clipped text wrapper");
        };
        let RenderNode::TextLines { lines, .. } = &text_wrap[0] else {
            panic!("expected TextLines");
        };
        assert!(lines.len() > 1, "a token wider than the column must hard-break onto multiple lines");
    }

    #[test]
    fn row_height_grows_with_tallest_cell_without_moving_other_rows() {
        let table = Table::new().columns([TableColumn::fixed(30.0), TableColumn::fixed(30.0)]).rows([
            row(&["kurz", "kurz"]),
            row(&["ein sehr sehr sehr sehr langer Zellinhalt der umbricht", "kurz"]),
            row(&["kurz", "kurz"]),
        ]);
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 400.0,
        };
        let LayoutResult::Fit(node) = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children: rows, .. } = node.untagged() else {
            panic!("expected Group");
        };
        assert_eq!(rows.len(), 3);
        let heights: Vec<f32> = rows
            .iter()
            .map(|r| match r.untagged() {
                RenderNode::Group { area, .. } => area.height,
                _ => panic!("expected Group"),
            })
            .collect();
        assert!(heights[1] > heights[0], "the row with more content must be taller");
        assert_eq!(heights[0], heights[2], "unrelated rows keep their own (equal) height");

        // Rows must not overlap vertically: each row's y must be >= the
        // previous row's y + height.
        let ys: Vec<f32> = rows
            .iter()
            .map(|r| match r.untagged() {
                RenderNode::Group { area, .. } => area.y,
                _ => unreachable!(),
            })
            .collect();
        assert!(ys[1] >= ys[0] + heights[0] - EPS);
        assert!(ys[2] >= ys[1] + heights[1] - EPS);
    }

    #[test]
    fn striped_alternates_and_survives_a_split() {
        let table = Table::new()
            .columns([TableColumn::flex(1.0)])
            .header(["H"])
            .striped(Color::rgb(240, 240, 240))
            .rows((0..6).map(|i| row(&[Box::leak(format!("R{i}").into_boxed_str())])));
        let c = ctx();
        let mut warnings = Vec::new();
        // Force a split after the header + 2 rows (each ~22.4pt: 14.4pt
        // line height + 2*4pt cell padding).
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 3.5 * 22.4,
        };
        let LayoutResult::Split { remainder, .. } = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected a Split");
        };
        let Element::Table(remainder_table) = remainder else {
            panic!("expected Table remainder");
        };
        // Row 2 (0-indexed) is the first row on the continuation page;
        // row_offset must reflect its true absolute index so striping
        // continues correctly instead of resetting.
        assert_eq!(remainder_table.row_offset, 2);
    }

    #[test]
    fn oversized_row_forces_its_own_page() {
        let table = Table::new()
            .columns([TableColumn::flex(1.0)])
            .rows([row(&["normal"]), row(&["a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\nn\no\np"])]);
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        let mut pages = 0;
        let mut current = Element::Table(table);
        loop {
            match current.layout(&c, area, &mut warnings, pages + 1) {
                LayoutResult::Fit(_) => {
                    pages += 1;
                    break;
                }
                LayoutResult::Split { remainder, .. } => {
                    pages += 1;
                    current = remainder;
                }
            }
            if pages > 50 {
                panic!("pagination did not terminate");
            }
        }
        assert!(pages >= 2, "the oversized row should push onto its own page");
        assert!(warnings.iter().any(|w| w.kind == LayoutWarningKind::ForcedPageBreak));
    }

    #[test]
    fn table_column_align_positions_short_content_in_the_column() {
        let table = Table::new()
            .columns([TableColumn::fixed(100.0).align(Align::End)])
            .rows([row(&["42"])]);
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let LayoutResult::Fit(node) = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children: rows, .. } = node.untagged() else {
            panic!("expected Group");
        };
        let RenderNode::Group { children: cells, .. } = rows[0].untagged() else {
            panic!("expected row group");
        };
        let RenderNode::Group { children: cell_inner, .. } = cells[0].untagged() else {
            panic!("expected cell group");
        };
        let RenderNode::Group { area: cell_area, .. } = cell_inner[0].untagged() else {
            panic!("expected clipped cell wrapper");
        };
        // "42" is much narrower than the 100pt column; End-align must
        // push it toward the right edge, not leave it at x=0.
        assert!(cell_area.x > 50.0, "expected right-aligned cell, got x={}", cell_area.x);
    }

    fn cell(text: &str) -> TableCell {
        TableCell::from(text)
    }

    #[test]
    fn rowspan_cell_spans_multiple_rows_as_one_atomic_block() {
        let table = Table::new()
            .columns([TableColumn::fixed(30.0), TableColumn::fixed(30.0)])
            .rows(vec![
                vec![TableCell::new("Summe").rowspan(2), cell("Zeile 1")],
                // Column 0 is covered by the rowspan cell above — this row
                // supplies only its own (column 1) cell, same convention as
                // HTML <tr>/<td>.
                vec![cell("Zeile 2")],
            ]);
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 400.0,
        };
        let LayoutResult::Fit(node) = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children: blocks, .. } = node.untagged() else {
            panic!("expected Group");
        };
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        // Both rows must merge into one atomic block, not two separate
        // row groups.
        assert_eq!(
            blocks.len(),
            1,
            "expected the 2-row span to render as a single block, got {} top-level children",
            blocks.len()
        );
        let RenderNode::Group {
            area: block_area,
            children: block_rows,
            ..
        } = &blocks[0]
        else {
            panic!("expected block group");
        };
        // The block contains one `TableRow` per visual row (issue #27),
        // each holding that row's own cells.
        assert_eq!(
            block_rows.len(),
            2,
            "expected 2 row children in the block, got {}",
            block_rows.len()
        );
        let total_cells: usize = block_rows
            .iter()
            .map(|r| match r.untagged() {
                RenderNode::Group { children, .. } => children.len(),
                _ => panic!("expected row group"),
            })
            .sum();
        // 3 rendered cells total: "Summe" (once, spanning both rows),
        // "Zeile 1", "Zeile 2".
        assert_eq!(total_cells, 3, "expected 3 rendered cells, got {total_cells}");
        // The block covers both rows' height (single-row height is
        // 22.4pt, same constant as `striped_alternates_and_survives_a_split`).
        assert!(
            block_area.height > 30.0,
            "block should cover both rows, got height {}",
            block_area.height
        );
    }

    #[test]
    fn rowspan_never_splits_across_a_page_boundary() {
        let mut rows: Vec<Vec<TableCell>> = (0..3).map(|i| vec![cell(&format!("R{i}")), cell("x")]).collect();
        rows.push(vec![TableCell::new("Spanned").rowspan(2), cell("y0")]);
        rows.push(vec![cell("y1")]);
        let table = Table::new()
            .columns([TableColumn::fixed(30.0), TableColumn::fixed(30.0)])
            .rows(rows);
        let c = ctx();
        let mut warnings = Vec::new();
        // Single-row height is 22.4pt (14.4pt line height + 2*4pt cell
        // padding, same constant as `striped_alternates_and_survives_a_split`).
        // 4 rows' worth of budget lands the natural split right in the
        // middle of the 2-row span if it weren't treated as atomic.
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 4.0 * 22.4,
        };
        let LayoutResult::Split { current, remainder } = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected a Split");
        };
        let RenderNode::Group { children, .. } = current.untagged() else {
            panic!("expected Group");
        };
        assert_eq!(
            children.len(),
            3,
            "the rowspan block must not partially fit onto the current page, got {} rows",
            children.len()
        );
        let Element::Table(remainder_table) = remainder else {
            panic!("expected Table remainder");
        };
        assert_eq!(
            remainder_table.rows.len(),
            2,
            "the whole 2-row span must move to the continuation page together"
        );
        assert_eq!(remainder_table.row_offset, 3);
    }

    #[test]
    fn continuation_row_with_too_many_cells_still_reports_overflow() {
        let table = Table::new()
            .columns([TableColumn::fixed(30.0), TableColumn::fixed(30.0)])
            .rows(vec![
                vec![TableCell::new("Spanned").rowspan(2), cell("a")],
                // Column 0 is blocked by the rowspan above (only column 1 is
                // free); this row wrongly supplies 2 cells anyway.
                vec![cell("b"), cell("c")],
            ]);
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 400.0,
        };
        // Only the `warnings` out-parameter matters for this test; the
        // layout result itself is exercised elsewhere.
        let _ = Element::Table(table).layout(&c, area, &mut warnings, 1);
        assert!(warnings.iter().any(|w| w.kind == LayoutWarningKind::TableRowOverflow));
    }

    #[test]
    fn cell_background_overrides_the_row_stripe() {
        let stripe = Color::rgb(240, 240, 240);
        let cell_bg = Color::rgb(255, 0, 0);
        let table = Table::new()
            .columns([TableColumn::fixed(30.0), TableColumn::fixed(30.0)])
            .striped(stripe)
            .rows(vec![
                vec![cell("a"), cell("b")],
                vec![TableCell::new("c").background(cell_bg), cell("d")], // striped row (index 1)
            ]);
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 400.0,
        };
        let LayoutResult::Fit(node) = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children: blocks, .. } = node.untagged() else {
            panic!("expected Group");
        };
        let RenderNode::Group {
            background: row_bg,
            children: cells,
            ..
        } = blocks[1].untagged()
        else {
            panic!("expected row group");
        };
        // The row's own Group.background still carries the stripe...
        assert_eq!(*row_bg, Some(stripe));
        // ...but the styled cell paints its own Rect on top of it, with
        // its own color, not the stripe's.
        let has_cell_rect = cells.iter().any(|cell_node| {
            let RenderNode::Group {
                children: cell_children, ..
            } = cell_node.untagged()
            else {
                return false;
            };
            cell_children
                .iter()
                .any(|n| matches!(n, RenderNode::Rect { background: Some(bg), .. } if *bg == cell_bg))
        });
        assert!(
            has_cell_rect,
            "expected a cell-level background Rect overriding the stripe, got: {cells:?}"
        );
    }

    #[test]
    fn cell_padding_overrides_the_table_default() {
        let table = Table::new()
            .columns([TableColumn::fixed(60.0)])
            .cell_padding(4.0)
            .rows(vec![vec![TableCell::new("x").padding(20.0)]]);
        let c = ctx();
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 400.0,
        };
        let LayoutResult::Fit(node) = Element::Table(table).layout(&c, area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        let RenderNode::Group { children: blocks, .. } = node.untagged() else {
            panic!("expected Group");
        };
        // Row height must reflect the cell's own (larger) padding, not
        // the table's default 4.0 — content height (14.4pt line) + 2*20pt.
        let RenderNode::Group { area: row_area, .. } = blocks[0].untagged() else {
            panic!("expected row group");
        };
        assert!(
            row_area.height > 14.4 + 2.0 * 20.0 - EPS,
            "expected the cell's own padding to grow the row, got height {}",
            row_area.height
        );
    }

    fn layout_table(table: Table, width: f32) -> RenderNode {
        let mut warnings = Vec::new();
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width,
            height: 400.0,
        };
        let LayoutResult::Fit(node) = Element::Table(table).layout(&ctx(), area, &mut warnings, 1) else {
            panic!("expected Fit");
        };
        node
    }

    fn rows_of(node: &RenderNode) -> &[RenderNode] {
        let RenderNode::Group { children, .. } = node.untagged() else {
            panic!("expected table group");
        };
        children
    }

    fn row_height(row: &RenderNode) -> f32 {
        let RenderNode::Group { area, .. } = row.untagged() else {
            panic!("expected row group");
        };
        area.height
    }

    /// Top of the first text line in cell `col` of `row`, relative to the row's top.
    fn cell_text_offset(row: &RenderNode, col: usize) -> f32 {
        let RenderNode::Group {
            area: row_area,
            children: cells,
            ..
        } = row.untagged()
        else {
            panic!("expected row group");
        };
        let RenderNode::Group {
            children: cell_children, ..
        } = cells[col].untagged()
        else {
            panic!("expected cell group");
        };
        let text_y = match cell_children[0].untagged() {
            RenderNode::Group { children: inner, .. } => match inner[0].untagged() {
                RenderNode::TextLines { area, .. } => area.y,
                other => panic!("expected TextLines, got {other:?}"),
            },
            RenderNode::TextLines { area, .. } => area.y,
            other => panic!("expected TextLines or Group, got {other:?}"),
        };
        text_y - row_area.y
    }

    /// Free space above/below a one-line cell in a three-line row:
    /// two lines of 12pt at 1.2 line height.
    const TWO_LINES: f32 = 2.0 * 14.4;

    #[test]
    fn table_cell_vertical_align_offsets_content() {
        // Column 0 sets each row's height (three lines); column 1 holds one
        // line aligned Top, Middle, Bottom in rows 0, 1, 2.
        let multiline = "Line1\nLine2\nLine3";
        let table = Table::new()
            .cell_padding(0.0)
            .columns([TableColumn::fixed(50.0), TableColumn::fixed(50.0)])
            .rows(vec![
                vec![TableCell::new(multiline), TableCell::new("Top").vertical_align(VerticalAlign::Top)],
                vec![
                    TableCell::new(multiline),
                    TableCell::new("Middle").vertical_align(VerticalAlign::Middle),
                ],
                vec![
                    TableCell::new(multiline),
                    TableCell::new("Bottom").vertical_align(VerticalAlign::Bottom),
                ],
            ]);
        let node = layout_table(table, 100.0);
        let rows = rows_of(&node);
        assert_eq!(cell_text_offset(&rows[0], 1), 0.0, "Top");
        assert!((cell_text_offset(&rows[1], 1) - TWO_LINES / 2.0).abs() < EPS, "Middle");
        assert!((cell_text_offset(&rows[2], 1) - TWO_LINES).abs() < EPS, "Bottom");
    }

    #[test]
    fn vertical_align_precedence_is_cell_then_column_then_table() {
        // Column 0 sets the row height (three lines). The table says Bottom,
        // columns 2 and 3 say Middle, the cell in column 3 says Top.
        let table = Table::new()
            .cell_padding(0.0)
            .vertical_align(VerticalAlign::Bottom)
            .columns([
                TableColumn::fixed(30.0),
                TableColumn::fixed(30.0),
                TableColumn::fixed(30.0).vertical_align(VerticalAlign::Middle),
                TableColumn::fixed(30.0).vertical_align(VerticalAlign::Middle),
            ])
            .rows(vec![vec![
                TableCell::new("L1\nL2\nL3"),
                TableCell::new("B"),
                TableCell::new("M"),
                TableCell::new("T").vertical_align(VerticalAlign::Top),
            ]]);
        let node = layout_table(table, 120.0);
        let row = &rows_of(&node)[0];
        assert!((cell_text_offset(row, 1) - TWO_LINES).abs() < EPS, "table default applies");
        assert!((cell_text_offset(row, 2) - TWO_LINES / 2.0).abs() < EPS, "column beats table");
        assert_eq!(cell_text_offset(row, 3), 0.0, "cell beats column");
    }

    #[test]
    fn min_row_height_is_a_floor_that_content_can_exceed() {
        let table = Table::new()
            .cell_padding(0.0)
            .min_row_height(20.0)
            .vertical_align(VerticalAlign::Middle)
            .columns([TableColumn::fixed(20.0), TableColumn::fixed(20.0)])
            .header(["H", "H"])
            .rows(vec![
                vec![TableCell::new("A"), TableCell::new("B")],
                vec![TableCell::new("C"), TableCell::new("L1\nL2")],
            ]);
        let node = layout_table(table, 40.0);
        let rows = rows_of(&node);
        assert!((row_height(&rows[0]) - 20.0).abs() < EPS, "header grows to the minimum");
        assert!((row_height(&rows[1]) - 20.0).abs() < EPS, "short row grows to the minimum");
        assert!(
            (cell_text_offset(&rows[1], 0) - (20.0 - 14.4) / 2.0).abs() < EPS,
            "one line is centred within the minimum height"
        );
        assert!(
            (row_height(&rows[2]) - 2.0 * 14.4).abs() < EPS,
            "taller content still grows the row"
        );
    }
}
