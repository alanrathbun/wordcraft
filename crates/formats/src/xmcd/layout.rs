use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use wordcraft_doc::props::{Align, Border, Borders, CharProps, TabAlign, TabStop, TableProps, VAlign};
use wordcraft_doc::styles::StyleSheet;
use wordcraft_doc::{Block, Blocks, Cell, InlineObject, Paragraph, Row, Table};

use super::{Node, position};

pub(super) struct TextStyles<'a>(HashMap<&'a str, &'a Node>);

impl<'a> TextStyles<'a> {
    pub(super) fn new(worksheet: &'a Node) -> Self {
        let styles = worksheet
            .child(1, "settings")
            .and_then(|settings| settings.child(1, "presentation"))
            .and_then(|presentation| presentation.child(1, "textRendering"))
            .and_then(|rendering| rendering.child(1, "textStyles"));
        Self(
            styles
                .into_iter()
                .flat_map(|styles| &styles.children)
                .filter(|style| style.ns == 1 && style.name == "textStyle")
                .map(|style| (style.attr("name"), style))
                .collect(),
        )
    }

    fn property(&self, paragraph: &'a Node, group: &str, key: &str) -> &'a str {
        let direct = paragraph.attr(key);
        if !matches!(direct, "" | "inherit") {
            return direct;
        }
        let mut style = paragraph.attr("style");
        for _ in 0..32 {
            let Some(node) = self.0.get(style) else { break };
            if let Some(value) = node.child(1, group).map(|attrs| attrs.attr(key)).filter(|value| !matches!(*value, "" | "inherit")) {
                return value;
            }
            style = node.attr("base-style");
        }
        ""
    }

    pub(super) fn character_props(&self, source: &'a Node) -> CharProps {
        let property = |key: &str| self.property(source, "inlineAttr", key);
        let mut props = CharProps::default();
        character_attrs(&mut props, property);
        props
    }

    pub(super) fn apply(&self, source: &'a Node, paragraph: &mut Paragraph) {
        paragraph.props.align = match self.property(source, "blockAttr", "text-align") {
            "left" => Some(Align::Left),
            "right" => Some(Align::Right),
            "center" => Some(Align::Center),
            "justify" | "justified" => Some(Align::Justify),
            _ => None,
        };
        let points = |key| self.property(source, "blockAttr", key).parse::<f32>().ok().filter(|value| value.is_finite() && value.abs() <= 720.0);
        paragraph.props.indent_left = points("margin-left");
        paragraph.props.indent_right = points("margin-right");
        paragraph.props.indent_first = points("text-indent");
    }
}

pub(super) fn character_attrs<'a>(props: &mut CharProps, property: impl Fn(&str) -> &'a str) {
    let font = property("font-family");
    if !matches!(font, "" | "inherit") && !font.contains([';', '#']) {
        props.font = Some(font.to_owned());
    }
    if let Some(size) = property("font-size").parse::<f32>().ok().filter(|size| (1.0..=400.0).contains(size)) {
        props.size = Some(size);
    }
    match property("font-weight") {
        "bold" => props.bold = Some(true),
        "normal" => props.bold = Some(false),
        _ => {}
    }
    match property("font-style") {
        "italic" | "oblique" => props.italic = Some(true),
        "normal" => props.italic = Some(false),
        _ => {}
    }
}

pub(super) struct Placed<'a> {
    pub(super) container: &'a Node,
    pub(super) region: &'a Node,
    pub(super) blocks: Range<usize>,
}

#[derive(Clone, Copy)]
struct Bounds {
    left: u32,
    right: u32,
    baseline: f64,
}

fn bounds(region: &Node) -> Option<Bounds> {
    if region.child(1, "math").is_none() && region.child(1, "text").is_none() {
        return None;
    }
    let left = region.attr("left").parse::<f64>().ok()?;
    let width = region.attr("width").parse::<f64>().ok()?;
    let right = left + width;
    if !(0.0..=10_000.0).contains(&left) || !(left + 1.0..=10_000.0).contains(&right) {
        return None;
    }
    let baseline = region.attr("align-y").parse::<f64>().ok().filter(|value| value.is_finite()).unwrap_or_else(|| position(region, "top"));
    Some(Bounds { left: left.round() as u32, right: right.round() as u32, baseline })
}

struct Positioned<'a> {
    bounds: Bounds,
    placement: &'a Placed<'a>,
}

fn same_row(previous: Bounds, next: Bounds) -> bool {
    next.left >= previous.left.saturating_add(12) && next.left.saturating_add(4) >= previous.right && (next.baseline - previous.baseline).abs() <= 6.0
}

/// How close (in worksheet units) a region's edge must be to a column edge an earlier row made to
/// take that edge. Regions placed by eye a few units apart then share one column instead of
/// leaving a sliver column between them, which every row would have to span.
const SNAP: u32 = 4;

/// Whether the text keeps its place when its cell grows to the right: paragraphs that start at the
/// left edge do, centred and right-aligned ones would move.
fn starts_at_left(blocks: &[std::sync::Arc<Block>]) -> bool {
    blocks.iter().all(|block| block.as_para().is_some_and(|p| !matches!(p.props.align, Some(Align::Right | Align::Center))))
}

/// Whether the region's cell may be wider than the region: math and text that starts at the left
/// stay where they are in a wider cell.
fn grows(blocks: &Blocks, cell: &Positioned<'_>) -> bool {
    cell.placement.region.child(1, "math").is_some() || blocks.get(cell.placement.blocks.clone()).is_some_and(starts_at_left)
}

/// Where the cell of region `index` ends: at the next region for a cell that [`grows`] (no empty
/// cell fills the gap between them), at its own right edge otherwise.
fn end_of_cell(blocks: &Blocks, row: &[Positioned<'_>], index: usize, cell: &Positioned<'_>) -> u32 {
    let Some(next) = row.get(index + 1) else { return cell.bounds.right };
    if grows(blocks, cell) { next.bounds.left } else { cell.bounds.right.min(next.bounds.left) }
}

/// The column edges the row needs. The last region's right edge isn't one when its cell [`grows`]:
/// that cell ends where the table does, so rows of different lengths don't each add a column.
fn column_edges<'a>(blocks: &'a Blocks, row: &'a [Positioned<'a>]) -> impl Iterator<Item = u32> + 'a {
    row.iter().enumerate().flat_map(move |(index, cell)| {
        let end = (index + 1 < row.len() || !grows(blocks, cell)).then(|| end_of_cell(blocks, row, index, cell));
        std::iter::once(cell.bounds.left).chain(end)
    })
}

/// Move each edge of `row` onto the nearest of `edges` within [`SNAP`], when the region stays
/// wider than nothing and to the right of the region before it.
fn snap(row: &mut [Positioned<'_>], edges: &BTreeSet<u32>) {
    let near = |at: u32| {
        let below = edges.range(..=at).next_back().copied();
        let above = edges.range(at..).next().copied();
        [below, above].into_iter().flatten().filter(|edge| edge.abs_diff(at) <= SNAP).min_by_key(|edge| edge.abs_diff(at))
    };
    let mut floor = 0;
    for cell in row {
        if let Some(left) = near(cell.bounds.left).filter(|left| *left >= floor && *left < cell.bounds.right) {
            cell.bounds.left = left;
        }
        if let Some(right) = near(cell.bounds.right).filter(|right| *right > cell.bounds.left) {
            cell.bounds.right = right;
        }
        floor = cell.bounds.left + 1;
    }
}

fn table(blocks: &Blocks, rows: &[Vec<Positioned<'_>>], edges: &BTreeSet<u32>, page_width: f32) -> Option<Table> {
    let mut grid: Vec<_> = edges.iter().copied().collect();
    let start = *grid.first()? as f32;
    let drawn = *grid.last()?;
    // A row that ends in text starting at the left gets the room up to the right margin: the
    // worksheet's region was as wide as its own fonts made the line, and ours may need more, so
    // the line would wrap in a cell that stops where the region did. A table with centred or
    // right-aligned text at its right edge stays as drawn: that text would move, and a column
    // added to hold it in place is one more edge every other row spans.
    let trailing_text = |row: &Vec<Positioned<'_>>| {
        row.last().is_some_and(|item| {
            item.placement.region.child(1, "text").is_some() && blocks.get(item.placement.blocks.clone()).is_some_and(starts_at_left)
        })
    };
    let keeps_edge = |row: &Vec<Positioned<'_>>| {
        row.last().is_some_and(|item| item.bounds.right == drawn && item.placement.region.child(1, "math").is_none()) && !trailing_text(row)
    };
    let margin = page_width.floor() as u32;
    if margin > drawn && rows.iter().any(trailing_text) && !rows.iter().any(keeps_edge) {
        grid.pop();
        grid.push(margin);
    }
    // The edge the regions drew is the last column edge when the margin took its place.
    let edge = |at: u32| grid.binary_search(&at).ok().or_else(|| (at == drawn).then(|| grid.len() - 1));
    let end = *grid.last()? as f32;
    let scale = (page_width / end).min(1.0);
    let make_cell = |blocks: Blocks, span: usize| {
        let mut cell = Cell::empty();
        if !blocks.is_empty() {
            cell.blocks = blocks;
        }
        cell.props.span = span as u32;
        cell.props.valign = Some(VAlign::Top);
        cell
    };
    let mut table_rows = Vec::new();
    for row in rows {
        let mut cursor = 0;
        let mut cells = Vec::new();
        for (index, item) in row.iter().enumerate() {
            let first = edge(item.bounds.left)?;
            let content = blocks.get(item.placement.blocks.clone())?.to_vec();
            let last = if index + 1 == row.len() && grows(blocks, item) { grid.len() - 1 } else { edge(end_of_cell(blocks, row, index, item))? };
            if first > cursor {
                cells.push(make_cell(Vec::new(), first - cursor));
            }
            cells.push(make_cell(content, last.checked_sub(first)?.max(1)));
            cursor = last;
        }
        if cursor + 1 < grid.len() {
            cells.push(make_cell(Vec::new(), grid.len() - 1 - cursor));
        }
        table_rows.push(Row { cells, ..Default::default() });
    }
    Some(Table {
        props: TableProps {
            borders: Some(Borders::all(Border::default())),
            width: Some((end - start) * scale),
            indent: Some(start * scale),
            cell_margins: Some([2.0, 3.0, 2.0, 5.0]),
            fixed: true,
            ..Default::default()
        },
        grid: grid
            .windows(2)
            .filter_map(|pair| {
                let [left, right] = pair else { return None };
                Some((right - left) as f32 * scale)
            })
            .collect(),
        rows: table_rows,
        ..Default::default()
    })
}

/// `paragraph` as a part of a paragraph of style `to`: when its own style is another, its text takes
/// the font and size it has now as its own, so it reads the same under `to`.
fn restyled(paragraph: &Paragraph, to: Option<&str>, styles: &StyleSheet) -> Option<Paragraph> {
    let mut paragraph = paragraph.clone();
    let own = paragraph.props.style.take();
    if own.as_deref() != to {
        paragraph
            .format(0, paragraph.len(), &|props| {
                let now = styles.resolve_char(own.as_deref(), props);
                props.font.get_or_insert(now.font);
                props.size.get_or_insert(now.size);
            })
            .ok()?;
    }
    paragraph.props.style = to.map(str::to_owned);
    Some(paragraph)
}

/// A tenth of an inch, in points: tab stops and indents sit on tenths, so the ruler and the
/// Tabs dialog show 3.1", not 3.068".
pub(super) const TENTH: f32 = 7.2;

fn tenths(points: f32) -> f32 {
    (points / TENTH).round() * TENTH
}

/// The rows as paragraphs, a row a paragraph with a tab stop where each region after the first
/// starts: the regions sit side by side as in a table, with nothing hidden to resize. An equation
/// wider than its place pushes the text after it to the next stop instead of wrapping. Text in
/// the row's last region wraps under itself (a hanging indent), and its further paragraphs follow
/// at that indent.
///
/// One paragraph has one style: the row takes the style its regions' paragraphs have (the
/// equations' style, which carries their size through a save), and a paragraph of no style keeps
/// its look as direct formatting ([`restyled`]). Stops and indents sit on tenths of an inch.
///
/// None when a row can't be one paragraph: a region before the last has more than one paragraph
/// or a table, the row starts with centred or right-aligned text, or its paragraphs have two
/// different styles.
fn tabbed(blocks: &Blocks, rows: &[Vec<Positioned<'_>>], page_width: f32, styles: &StyleSheet) -> Option<Blocks> {
    let end = rows.iter().filter_map(|row| row.last()).map(|cell| cell.bounds.right).max()? as f32;
    let scale = (page_width / end).min(1.0);
    let mut out = Blocks::new();
    for row in rows {
        let (first, rest) = row.split_first()?;
        let mut named = row
            .iter()
            .filter_map(|cell| blocks.get(cell.placement.blocks.clone()))
            .flatten()
            .filter_map(|block| block.as_para()?.props.style.as_deref());
        let style = named.next();
        if named.any(|other| Some(other) != style) {
            return None;
        }
        let [opening] = blocks.get(first.placement.blocks.clone())? else { return None };
        let mut line = restyled(opening.as_para()?, style, styles)?;
        if matches!(line.props.align, Some(Align::Right | Align::Center)) {
            return None;
        }
        let start = tenths(first.bounds.left as f32 * scale);
        let mut stops = Vec::new();
        let mut hang = start;
        let mut after = Vec::new();
        for (index, cell) in rest.iter().enumerate() {
            let (head, more) = blocks.get(cell.placement.blocks.clone())?.split_first()?;
            let head = restyled(head.as_para()?, style, styles)?;
            let last = index + 1 == rest.len();
            if !last && !more.is_empty() {
                return None;
            }
            let (pos, align) = match head.props.align {
                Some(Align::Right) => (cell.bounds.right as f32, TabAlign::Right),
                Some(Align::Center) => ((cell.bounds.left + cell.bounds.right) as f32 / 2.0, TabAlign::Center),
                _ => (cell.bounds.left as f32, TabAlign::Left),
            };
            let pos = tenths(pos * scale);
            stops.push(TabStop { pos, align, leader: Default::default() });
            if last && align == TabAlign::Left && cell.placement.region.child(1, "text").is_some() {
                hang = pos;
            }
            line.insert_text(line.len(), "\t", &CharProps::default()).ok()?;
            line.append(head);
            for block in more {
                let mut paragraph = restyled(block.as_para()?, style, styles)?;
                paragraph.props.indent_left = Some(pos + paragraph.props.indent_left.unwrap_or(0.0));
                after.push(Block::Para(paragraph).into());
            }
        }
        // Equations in the line, not displayed on lines of their own: a display equation takes
        // the paragraph's whole width and its own alignment, so the tab stops wouldn't place it.
        for object in &mut line.objects {
            if let InlineObject::Equation { display, .. } = object {
                *display = false;
            }
        }
        line.props.indent_left = Some(hang);
        line.props.indent_first = Some(start - hang);
        line.props.tabs = Some(stops);
        out.push(Block::Para(line).into());
        out.extend(after);
    }
    Some(out)
}

pub(super) fn arrange(blocks: &Blocks, placed: &[Placed<'_>], page_width: f32, styles: &StyleSheet) -> Blocks {
    if !page_width.is_finite() || page_width <= 0.0 {
        return blocks.clone();
    }
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(first) = placed.get(at) {
        let mut rows = Vec::new();
        let mut edges = BTreeSet::new();
        // The right edge of the widest row: where the table ends.
        let mut far = 0;
        let mut next = at;
        while let Some(head) = placed.get(next).filter(|head| std::ptr::eq(head.container, first.container)) {
            let Some(head_bounds) = bounds(head.region) else { break };
            let mut row = vec![Positioned { bounds: head_bounds, placement: head }];
            for item in placed.iter().skip(next + 1).take(wordcraft_doc::table::MAX_COLS / 2 - 1) {
                let Some(geometry) = bounds(item.region) else { break };
                if !std::ptr::eq(item.container, head.container) || (head_bounds.baseline - geometry.baseline).abs() > 6.0 {
                    break;
                }
                let index = row.partition_point(|cell| cell.bounds.left < geometry.left);
                if index.checked_sub(1).and_then(|index| row.get(index)).is_some_and(|left| !same_row(left.bounds, geometry))
                    || row.get(index).is_some_and(|right| !same_row(geometry, right.bounds))
                    || (item.region.child(1, "math").is_some() && row.iter().skip(index).any(|cell| cell.placement.region.child(1, "math").is_some()))
                {
                    break;
                }
                row.insert(index, Positioned { bounds: geometry, placement: item });
            }
            if row.len() < 2 || rows.len() == wordcraft_doc::table::MAX_ROWS {
                break;
            }
            snap(&mut row, &edges);
            // A row whose regions start elsewhere than the rows before it begins a table of its
            // own: in one table each would span the other's columns, and a column edge dragged in
            // one row would not be an edge of the next.
            if rows
                .first()
                .is_some_and(|first: &Vec<Positioned<'_>>| !first.iter().map(|cell| cell.bounds.left).eq(row.iter().map(|cell| cell.bounds.left)))
            {
                break;
            }
            let combined: BTreeSet<_> = edges.iter().copied().chain(column_edges(blocks, &row)).collect();
            if combined.len() > wordcraft_doc::table::MAX_COLS {
                break;
            }
            far = far.max(row.last().map_or(0, |cell| cell.bounds.right));
            next += row.len();
            rows.push(row);
            edges = combined;
        }
        edges.insert(far);
        if !rows.is_empty()
            && let Some(lines) = tabbed(blocks, &rows, page_width, styles)
        {
            out.extend(lines);
            at = next;
        } else if !rows.is_empty()
            && let Some(table) = table(blocks, &rows, &edges, page_width)
        {
            out.push(Block::Table(table).into());
            at = next;
        } else {
            out.extend_from_slice(blocks.get(first.blocks.clone()).unwrap_or_default());
            at += 1;
        }
    }
    out
}
