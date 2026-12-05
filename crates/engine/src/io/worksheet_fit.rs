//! Column widths for the layout tables of an imported worksheet.
//!
//! The importer sizes each column from the worksheet's regions, which are as wide as the
//! worksheet's own fonts drew them. Our equations are often wider, and one that wraps reads
//! badly, so after the results are calculated each equation column gets the width of its widest
//! equation, taken from the text beside it; tables one after another then share those widths, so
//! their text columns line up.

use std::sync::Arc;

use wordcraft_doc::{Block, Document, InlineObject, Table};

/// The share of the table's width its equation columns may take before the table counts as an
/// exception: it keeps its own widths, and the tables around it don't grow to match it.
const SHARE: f32 = 2.0 / 3.0;

/// What one table asks for.
struct Fit {
    /// Its place in the body.
    at: usize,
    /// The width for each column but the last.
    lead: Vec<f32>,
    /// The last column: the narrowest it may be, the width it has or its equations need, and
    /// whether it holds an equation.
    last: (f32, f32, bool),
    /// The room from the table's left edge to the right margin.
    room: f32,
    /// Whether the table ran to the right margin as imported: its last column takes what is left.
    full: bool,
}

/// Whether a cell of `column` holds an equation, or the picture a worksheet shows for one, on a
/// line of its own. A sentence with an equation in it may wrap as any sentence does.
fn has_equation(table: &Table, column: usize) -> bool {
    table.rows.iter().filter_map(|row| row.cells.get(column)).flat_map(|cell| &cell.blocks).any(|block| {
        block.as_para().is_some_and(|para| {
            para.objects.iter().any(|object| matches!(object, InlineObject::Equation { .. } | InlineObject::Image { .. }))
                && para.text.chars().all(|c| c == wordcraft_doc::para::OBJ || c.is_whitespace())
        })
    })
}

/// What `table` asks for, when it is a layout table whose rows are all a cell a column.
fn measure(doc: &Document, at: usize, table: &Table, text_width: f32) -> Option<Fit> {
    let columns = table.grid.len();
    let plain = table.rows.iter().all(|row| row.cells.len() == columns && row.cells.iter().all(|cell| cell.span() == 1));
    if !table.props.fixed || table.calc.is_some() || columns < 2 || !plain {
        return None;
    }
    let indent = table.props.indent.unwrap_or(0.0);
    let room = text_width - indent;
    let needs = wordcraft_layout::measure_table_columns(doc, table);
    let (last_need, lead_needs) = needs.split_last()?;
    let (last_width, lead_widths) = table.grid.split_last()?;
    if lead_needs.len() != lead_widths.len() || room <= 0.0 {
        return None;
    }
    let lead = lead_widths
        .iter()
        .zip(lead_needs)
        .enumerate()
        .map(|(column, (width, need))| if has_equation(table, column) { width.max(need.1.ceil()) } else { *width })
        .collect();
    let full = indent + table.grid.iter().sum::<f32>() >= text_width - 1.0;
    let ends_in_equation = has_equation(table, columns - 1);
    let last = if ends_in_equation { last_need.1.ceil().max(*last_width) } else { *last_width };
    Some(Fit { at, lead, last: (last_need.0.min(*last_width), last, ends_in_equation), room, full })
}

/// The widths `fit` gets with `lead` for its columns before the last, or none when the last
/// column would be left narrower than its longest word.
fn widths(fit: &Fit, lead: &[f32]) -> Option<Vec<f32>> {
    let taken: f32 = lead.iter().sum();
    let left = fit.room - taken;
    // A table that stopped short of the margin keeps its last column, wider for an equation.
    let last = if fit.full { left } else { fit.last.1.min(left) };
    (last >= fit.last.0 && last > 0.0).then(|| lead.iter().copied().chain(std::iter::once(last)).collect())
}

/// Widen the equation columns of the worksheet's layout tables to their equations.
pub(super) fn fit(doc: &mut Document) {
    let text_width = doc.last_section.text_width();
    let fits: Vec<Option<Fit>> = doc
        .body
        .iter()
        .enumerate()
        .map(|(at, block)| match block.as_ref() {
            Block::Table(table) => measure(doc, at, table, text_width),
            Block::Para(_) => None,
        })
        .collect();
    let mut start = 0;
    while start < fits.len() {
        // A run of tables one after another with as many columns as each other.
        let columns = fits[start].as_ref().map(|fit| fit.lead.len());
        let mut end = start + 1;
        while columns.is_some() && fits.get(end).is_some_and(|next| next.as_ref().map(|fit| fit.lead.len()) == columns) {
            end += 1;
        }
        let run: Vec<&Fit> = fits[start..end].iter().flatten().collect();
        let modest = |fit: &&Fit| fit.lead.iter().sum::<f32>() <= fit.room * SHARE;
        let mut shared = vec![0.0f32; columns.unwrap_or(0)];
        for fit in run.iter().copied().filter(modest) {
            for (width, own) in shared.iter_mut().zip(&fit.lead) {
                *width = width.max(*own);
            }
        }
        for fit in run {
            let together = modest(&fit).then(|| widths(fit, &shared)).flatten();
            let Some(grid) = together.or_else(|| widths(fit, &fit.lead)) else { continue };
            if let Some(Block::Table(table)) = doc.body.get_mut(fit.at).map(Arc::make_mut) {
                table.props.width = Some(grid.iter().sum());
                table.grid = grid;
            }
        }
        start = end;
    }
}
