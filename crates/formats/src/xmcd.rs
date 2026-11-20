use std::collections::{HashMap, HashSet};

use quick_xml::{XmlVersion, events::Event, name::ResolveResult, reader::NsReader};
use wordcraft_calc::{Expr, Stmt};
use wordcraft_doc::{
    Block, Document, Paragraph, SectionProps,
    calc::{CalcRegion, CalcSettings, CalcState, UnitSystem},
    para::InlineObject,
};

const WORKSHEET: &[u8] = b"http://schemas.mathsoft.com/worksheet30";
const MATH: &[u8] = b"http://schemas.mathsoft.com/math30";

#[derive(Default)]
struct Node {
    ns: u8,
    name: String,
    attrs: HashMap<String, String>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn attr(&self, key: &str) -> &str {
        self.attrs.get(key).map_or("", String::as_str)
    }

    fn child(&self, ns: u8, name: &str) -> Option<&Node> {
        self.children.iter().find(|node| node.ns == ns && node.name == name)
    }

    fn math(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter(|node| node.ns == 2)
    }

    fn plain(&self, out: &mut String) {
        if self.ns == 1 && matches!(self.name.as_str(), "sp" | "tab") {
            let count = self.attr("count").parse::<usize>().unwrap_or(1).clamp(1, 256);
            out.extend(std::iter::repeat_n(' ', count));
        }
        out.push_str(&self.text);
        for node in &self.children {
            node.plain(out);
        }
    }
}

fn read(bytes: &[u8]) -> Result<Node, String> {
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("Mathcad worksheet exceeds 64 MiB".into());
    }
    let decoded = super::txt::decode(bytes);
    let mut reader = NsReader::from_str(&decoded);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = vec![Node::default()];
    let mut count = 0;
    loop {
        match reader.read_event().map_err(|error| error.to_string())? {
            Event::Start(element) => {
                count += 1;
                if stack.len() > 64 || count > 500_000 {
                    return Err("Mathcad worksheet is too complex".into());
                }
                let (namespace, local) = reader.resolver().resolve_element(element.name());
                let ns = match namespace {
                    ResolveResult::Bound(uri) if uri.as_ref() == WORKSHEET => 1,
                    ResolveResult::Bound(uri) if uri.as_ref() == MATH => 2,
                    _ => 0,
                };
                let mut node = Node { ns, name: String::from_utf8_lossy(local.as_ref()).into_owned(), ..Node::default() };
                for attr in element.attributes() {
                    let attr = attr.map_err(|error| error.to_string())?;
                    let key = String::from_utf8_lossy(attr.key.as_ref());
                    if matches!(
                        key.as_ref(),
                        "region-id"
                            | "align-y"
                            | "top"
                            | "left"
                            | "subscript"
                            | "rows"
                            | "cols"
                            | "count"
                            | "array-origin"
                            | "disable-calc"
                            | "name"
                            | "fixity"
                    ) {
                        let value =
                            attr.decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder()).map_err(|error| error.to_string())?;
                        node.attrs.insert(key.into_owned(), value.into_owned());
                    }
                }
                stack.push(node);
            }
            Event::End(_) => {
                let node = stack.pop().ok_or("Invalid Mathcad XML")?;
                stack.last_mut().ok_or("Invalid Mathcad XML")?.children.push(node);
            }
            Event::Text(value) => {
                let value = value.decode().map_err(|error| error.to_string())?;
                push_text(&mut stack, &value)?;
            }
            Event::CData(value) => {
                let value = value.decode().map_err(|error| error.to_string())?;
                push_text(&mut stack, &value)?;
            }
            Event::GeneralRef(reference) => {
                if let Some(value) = reference.resolve_char_ref().map_err(|error| error.to_string())? {
                    push_text(&mut stack, value.encode_utf8(&mut [0; 4]))?;
                } else {
                    let name = reference.decode().map_err(|error| error.to_string())?;
                    let value = quick_xml::escape::resolve_predefined_entity(&name).ok_or("Unknown Mathcad XML entity")?;
                    push_text(&mut stack, value)?;
                }
            }
            Event::DocType(_) => return Err("Mathcad XML document types are unsupported".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    let [outer] = stack.as_mut_slice() else { return Err("Unclosed Mathcad XML element".into()) };
    if !outer.text.trim().is_empty() || outer.children.len() != 1 {
        return Err("Expected one Mathcad worksheet".into());
    }
    outer.children.pop().filter(|node| node.ns == 1 && node.name == "worksheet").ok_or_else(|| "Expected a Mathcad 14/15 worksheet".into())
}

fn push_text(stack: &mut [Node], value: &str) -> Result<(), String> {
    let node = stack.last_mut().ok_or("Invalid Mathcad XML")?;
    if let Some(tail) = node.children.last_mut().filter(|tail| tail.name.is_empty()) {
        tail.text.push_str(value);
    } else if node.children.is_empty() {
        node.text.push_str(value);
    } else if !value.trim().is_empty() || node.ns == 1 && matches!(node.name.as_str(), "p" | "b" | "i" | "u" | "f" | "c" | "sub" | "sup") {
        node.children.push(Node { text: value.to_owned(), ..Node::default() });
    }
    Ok(())
}

fn identifier(node: &Node) -> Option<String> {
    let base = node.text.trim();
    let subscript = node.attr("subscript");
    let name = if subscript.is_empty() { base.to_owned() } else { format!("{base}_{subscript}") };
    let mut chars = name.chars();
    if !chars.next().is_some_and(|ch| ch.is_alphabetic() || ch == '°')
        || !chars.all(|ch| ch.is_alphabetic() || ch.is_ascii_digit() || matches!(ch, '_' | '.' | '°'))
        || (!name.contains('.') && name.split('_').any(str::is_empty))
    {
        return None;
    }
    Some(name)
}

#[derive(Default)]
struct Names {
    used: HashSet<String>,
    current: HashMap<String, String>,
    next: HashMap<String, usize>,
    normalized: HashMap<String, String>,
}

impl Names {
    fn identifier(&self, node: &Node) -> Option<String> {
        let name = identifier(node)?;
        Some(self.normalized.get(&name).cloned().unwrap_or(name))
    }

    fn definition(&mut self, name: &str) -> String {
        let renamed = if self.current.contains_key(name) || wordcraft_calc::check_name(name).is_err() {
            let next = self.next.entry(name.to_owned()).or_insert(2);
            loop {
                let candidate = if *next <= 26 { format!("{name}{}", char::from(b'a' + (*next as u8 - 1))) } else { format!("{name}_{next}") };
                *next += 1;
                if wordcraft_calc::check_name(&candidate).is_ok() && self.used.insert(candidate.clone()) {
                    break candidate;
                }
            }
        } else {
            name.to_owned()
        };
        self.current.insert(name.to_owned(), renamed.clone());
        renamed
    }

    fn reserve(&mut self, node: &Node, dotted: &mut Vec<String>) {
        if node.ns == 2
            && node.name == "id"
            && let Some(name) = identifier(node)
        {
            if name.contains('.') {
                dotted.push(name);
            } else {
                self.used.insert(name);
            }
        }
        for child in &node.children {
            self.reserve(child, dotted);
        }
    }

    fn normalize_dotted(&mut self, dotted: Vec<String>) {
        let mut suffixes = HashMap::new();
        for name in dotted {
            if self.normalized.contains_key(&name) {
                continue;
            }
            let base = name.split(['_', '.']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("_");
            let mut candidate = base.clone();
            let suffix = suffixes.entry(base.clone()).or_insert(2);
            while wordcraft_calc::check_name(&candidate).is_err() || !self.used.insert(candidate.clone()) {
                candidate = format!("{base}_{suffix}");
                *suffix += 1;
            }
            self.normalized.insert(name, candidate);
        }
    }
}

fn expr(node: &Node, names: &Names, locals: &[String]) -> Option<String> {
    let children: Vec<_> = node.math().collect();
    let result = match (node.name.as_str(), children.as_slice()) {
        ("id", []) => {
            let name = names.identifier(node)?;
            if locals.contains(&name) {
                name
            } else if let Some(current) = names.current.get(&name) {
                current.clone()
            } else if name == "R" {
                "°R".into()
            } else {
                name
            }
        }
        ("real", []) => {
            let value = node.text.trim();
            value.parse::<f64>().ok().filter(|number| number.is_finite())?;
            if value.starts_with('-') { format!("({value})") } else { value.trim_start_matches('+').to_owned() }
        }
        ("str", []) if !node.text.contains(['"', '\\', '\n', '\r']) => format!("\"{}\"", node.text),
        ("provenance", [inner]) => return expr(inner, names, locals),
        ("parens", [inner]) => format!("({})", expr(inner, names, locals)?),
        ("apply", [operator, value]) if node.attr("fixity") == "postfix" && operator.name == "id" => {
            let unit = expr(operator, names, locals)?;
            if !matches!(unit.as_str(), "°F" | "°C" | "°R") {
                return None;
            }
            format!("({} {unit})", expr(value, names, locals)?)
        }
        ("apply", [operator, operands @ ..]) => apply(operator, operands, names, locals)?,
        ("matrix", items) => {
            let rows = node.attr("rows").parse::<usize>().ok()?;
            let cols = node.attr("cols").parse::<usize>().ok()?;
            if cols == 0 || rows == 0 || rows.checked_mul(cols)? != items.len() || items.len() > 4096 {
                return None;
            }
            let items = expressions(items, names, locals)?;
            let rows: Vec<_> = items.chunks(cols).map(|row| row.join(", ")).collect();
            format!("[{}]", rows.join("; "))
        }
        ("range", [first, last]) => format!("{}..{}", expr(first, names, locals)?, expr(last, names, locals)?),
        ("range", [first, second, last]) => {
            format!("{}, {}..{}", expr(first, names, locals)?, expr(second, names, locals)?, expr(last, names, locals)?)
        }
        _ => return None,
    };
    (result.len() <= 16 * 1024).then_some(result)
}

fn expressions(nodes: &[&Node], names: &Names, locals: &[String]) -> Option<Vec<String>> {
    let mut length = 0;
    nodes
        .iter()
        .map(|node| {
            let source = expr(node, names, locals)?;
            length += source.len() + 2;
            (length <= 16 * 1024).then_some(source)
        })
        .collect()
}

fn apply(operator: &Node, operands: &[&Node], names: &Names, locals: &[String]) -> Option<String> {
    let operands: Vec<_> = match operands {
        [sequence] if sequence.name == "sequence" => sequence.math().collect(),
        _ => operands.to_vec(),
    };
    let args = expressions(&operands, names, locals)?;
    match (operator.name.as_str(), args.as_slice()) {
        ("Find" | "Minerr", _) => Some(format!("{}({})", operator.name, args.join(", "))),
        ("id", _) => {
            let name = expr(operator, names, locals)?;
            let name = match name.as_str() {
                "find" => "Find",
                "minerr" => "Minerr",
                other => other,
            };
            Some(format!("{name}({})", args.join(", ")))
        }
        ("indexer", [base, indexes @ ..]) if matches!(indexes.len(), 1 | 2) => Some(format!("{base}[{}]", indexes.join(", "))),
        ("neg" | "minus", [value]) => Some(format!("(-({value}))")),
        ("sqrt" | "absval" | "not" | "transpose" | "vectorSum", [value]) => {
            let function = match operator.name.as_str() {
                "absval" => "abs",
                "vectorSum" => "sum",
                name => name,
            };
            Some(format!("{function}({value})"))
        }
        (name, [left, right]) => {
            let symbol = match name {
                "plus" => "+",
                "minus" => "-",
                "mult" => "*",
                "div" => "/",
                "pow" => "^",
                "equal" => "==",
                "notEqual" => "!=",
                "lessThan" => "<",
                "greaterThan" => ">",
                "lessOrEqual" => "<=",
                "greaterOrEqual" => ">=",
                "and" => "and",
                "or" => "or",
                _ => return None,
            };
            Some(format!("({left} {symbol} {right})"))
        }
        _ => None,
    }
}

fn closes_solve(stmt: &Stmt) -> bool {
    let expr = match stmt {
        Stmt::Define { body, .. } | Stmt::DefineMany { body, .. } => body,
        Stmt::Eval { expr, .. } => expr,
        Stmt::Given | Stmt::Constraint { .. } => return false,
    };
    matches!(expr, Expr::Call(name, _) if matches!(name.as_str(), "Find" | "Minerr"))
}

fn evaluation(node: &Node, names: &Names, locals: &[String]) -> Option<String> {
    let mut children = node.math().filter(|child| child.name != "result");
    let expression = expr(children.next()?, names, locals)?;
    match (children.next(), children.next()) {
        (None, None) => Some(format!("{expression} =")),
        (Some(unit), None) if unit.name == "unitOverride" => {
            let units: Vec<_> = unit.math().collect();
            match units.as_slice() {
                [] => Some(format!("{expression} =")),
                [unit] if unit.name == "placeholder" => Some(format!("{expression} =")),
                [unit] => Some(format!("{expression} = ? {}", display_unit(unit, 0)?)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn display_unit(node: &Node, minimum: u8) -> Option<String> {
    let children: Vec<_> = node.math().collect();
    let (text, precedence) = match (node.name.as_str(), children.as_slice()) {
        ("parens" | "provenance", [inner]) => return display_unit(inner, minimum),
        ("apply", [operator, left, right]) if matches!(operator.name.as_str(), "mult" | "div") => {
            let symbol = if operator.name == "mult" { "·" } else { "/" };
            (format!("{}{symbol}{}", display_unit(left, 1)?, display_unit(right, 2)?), 1)
        }
        ("apply", [operator, base, power]) if operator.name == "pow" && power.name == "real" => {
            let exponent = power.text.trim().parse::<i32>().ok()?;
            let digits = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
            let suffix = digits.get(exponent.unsigned_abs() as usize).map_or_else(
                || format!("^{exponent}"),
                |digit| {
                    let sign = if exponent < 0 { "⁻" } else { "" };
                    format!("{sign}{digit}")
                },
            );
            (format!("{}{suffix}", display_unit(base, 3)?), 2)
        }
        _ => (expr(node, &Names::default(), &[])?, 3),
    };
    if precedence < minimum { Some(format!("({text})")) } else { Some(text) }
}

fn calculation(mut node: &Node, names: &mut Names) -> Option<String> {
    while node.name == "provenance" {
        node = node.math().next()?;
    }
    match node.name.as_str() {
        "eval" => evaluation(node, names, &[]),
        "define" => {
            let items: Vec<_> = node.math().collect();
            let [lhs, rhs] = items.as_slice() else { return None };
            let (targets, locals) = match lhs.name.as_str() {
                "id" => (vec![names.identifier(lhs)?], None),
                "matrix" | "sequence" if lhs.name == "sequence" || lhs.attr("cols") == "1" => {
                    let targets: Vec<_> = lhs.math().map(|node| id_node(node, names)).collect::<Option<_>>()?;
                    if targets.len() < 2 || targets.iter().collect::<HashSet<_>>().len() != targets.len() {
                        return None;
                    }
                    (targets, None)
                }
                "function" => {
                    let parts: Vec<_> = lhs.math().collect();
                    let [name, args] = parts.as_slice() else { return None };
                    if name.name != "id" || args.name != "boundVars" {
                        return None;
                    }
                    let params: Vec<_> = args.math().map(|node| id_node(node, names)).collect::<Option<_>>()?;
                    (vec![names.identifier(name)?], Some(params))
                }
                _ => return None,
            };
            let params: &[String] = locals.as_deref().unwrap_or_default();
            let rhs = if rhs.name == "eval" { evaluation(rhs, names, params) } else { expr(rhs, names, params) };
            let targets: Vec<_> = targets.iter().map(|name| names.definition(name)).collect();
            let rhs = rhs?;
            let [target] = targets.as_slice() else { return Some(format!("[{}] := {rhs}", targets.join("; "))) };
            match locals {
                Some(params) => Some(format!("{target}({}) := {rhs}", params.join(", "))),
                None => Some(format!("{target} := {rhs}")),
            }
        }
        "id" if node.text.trim() == "Given" => Some("Given".into()),
        _ => expr(node, names, &[]).map(|source| {
            if node.name == "apply" && node.math().next().is_some_and(|operator| operator.name == "equal") {
                source.get(1..source.len() - 1).unwrap_or(&source).to_owned()
            } else {
                format!("{source} =")
            }
        }),
    }
}

fn id_node(node: &Node, names: &Names) -> Option<String> {
    (node.name == "id").then(|| names.identifier(node)).flatten()
}

fn collect_regions<'a>(container: &'a Node, out: &mut Vec<&'a Node>) {
    let mut regions: Vec<_> = container.children.iter().filter(|child| child.ns == 1 && child.name == "region").collect();
    regions.sort_by(|left, right| {
        let y = |node: &Node| position(node, if node.attr("align-y").is_empty() { "top" } else { "align-y" });
        y(left).total_cmp(&y(right)).then_with(|| position(left, "left").total_cmp(&position(right, "left")))
    });
    for region in regions {
        if let Some(area) = region.child(1, "area") {
            collect_regions(area.child(1, "regions").unwrap_or(area), out);
        } else {
            out.push(region);
        }
    }
}

fn position(node: &Node, attr: &str) -> f64 {
    node.attr(attr).parse::<f64>().ok().filter(|value| value.is_finite()).unwrap_or(0.0)
}

fn note(region: &Node, feature: &str) -> Paragraph {
    let id = region.attr("region-id");
    Paragraph::with_text(&format!("[Mathcad region {id}: {feature} was not imported]"), Default::default())
}

pub(super) fn import(bytes: &[u8], page: Option<&SectionProps>) -> Result<Document, String> {
    let worksheet = read(bytes)?;
    let regions = worksheet.child(1, "regions").ok_or("Mathcad worksheet has no regions")?;
    let mut ordered = Vec::new();
    collect_regions(regions, &mut ordered);
    let mut names = Names::default();
    let mut dotted = Vec::new();
    names.reserve(regions, &mut dotted);
    names.normalize_dotted(dotted);
    let mut doc = Document::default();
    doc.body.clear();
    if let Some(page) = page {
        doc.last_section = page.clone();
    }
    let mut settings = CalcSettings::default();
    if let Some(config) = worksheet.child(1, "settings").and_then(|node| node.child(1, "calculation")) {
        if let Some(variables) = config.child(1, "builtInVariables") {
            settings.origin = match variables.attr("array-origin") {
                "1" => 1,
                "" | "0" => 0,
                _ => return Err("WordCraft supports Mathcad array origins of 0 or 1".into()),
            };
        }
        if config.child(1, "units").and_then(|node| node.child(1, "currentUnitSystem")).is_some_and(|node| node.attr("name") == "si") {
            settings.system = UnitSystem::Si;
        }
    }
    doc.calc_settings = Some(settings);
    let mut given = None;
    for (index, region) in ordered.into_iter().enumerate() {
        if let Some(math) = region.child(1, "math") {
            let paragraph = if math.attr("disable-calc") == "true" {
                note(region, "disabled calculation")
            } else if let Some((source, stmt)) = math.math().next().and_then(|root| calculation(root, &mut names)).and_then(|source| {
                let stmt = wordcraft_calc::parse(&source).ok()?;
                Some((source, stmt))
            }) {
                let object = if given.is_none()
                    && let Stmt::Constraint { lhs, rhs } = stmt
                {
                    let (linear, math) = wordcraft_calc::render::standalone_equality(lhs, rhs);
                    InlineObject::Equation { linear, display: true, math, calc: None }
                } else {
                    if matches!(stmt, Stmt::Given) {
                        given = Some((doc.body.len(), region));
                    } else if closes_solve(&stmt) {
                        given = None;
                    }
                    let calc = CalcRegion { id: index as u64 + 1, source, unit: None, precision: None, numbered: false, state: CalcState::Fresh };
                    InlineObject::Equation { linear: String::new(), display: true, math: Default::default(), calc: Some(Box::new(calc)) }
                };
                let mut paragraph = Paragraph::new();
                paragraph.insert_object(0, object, &Default::default()).map_err(|error| error.to_string())?;
                paragraph
            } else {
                if let Some((block, start)) = given.take()
                    && let Some(slot) = doc.body.get_mut(block)
                {
                    *slot = Block::Para(note(start, "solve block with an unsupported expression")).into();
                }
                note(region, "unsupported calculation")
            };
            doc.body.push(Block::Para(paragraph).into());
        } else if let Some(text) = region.child(1, "text") {
            for paragraph in text.children.iter().filter(|node| node.ns == 1 && node.name == "p") {
                let mut plain = String::new();
                paragraph.plain(&mut plain);
                doc.body.push(Block::Para(Paragraph::with_text(&plain, Default::default())).into());
            }
        } else {
            let feature = region.children.iter().find(|node| node.ns == 1).map_or("unsupported content", |node| node.name.as_str());
            doc.body.push(Block::Para(note(region, feature)).into());
        }
    }
    Ok(doc)
}
