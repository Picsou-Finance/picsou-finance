//! The part of Apache POI's XSSF reader the Finary import relies on: sheets by name (case
//! insensitive, as Workbook.getSheet), rows by index and each cell's POI type. La Première
//! Brique's exports (`native_sidecars::premiere_brique`) are read with it too.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use super::java_double::{self, JavaDouble};

/// Inflated size allowed for the parts of one package together. A real export is a few
/// megabytes; the tree built from a part weighs many times its XML.
const MAX_INFLATED_BYTES: u64 = 32 * 1024 * 1024;

/// Elements, attributes and texts held at once while a part is read. Rows and shared strings leave
/// the tree as soon as they are read, so this bounds one row (16,384 columns in Excel) and the
/// small parts, whatever the number of rows.
const MAX_LIVE_NODES: usize = 256 * 1024;

/// Rows, cells and shared strings kept from one package: 200,000 transactions of eight columns.
const MAX_ENTRIES: usize = 2_000_000;

/// Text copied from the shared strings to the cells of one package. Every cell may name the same
/// long string, so the size of the file does not bound it.
const MAX_SHARED_COPIES: usize = 64 * 1024 * 1024;

/// Attributes allowed on one element: looking for a duplicate compares each with the others.
const MAX_ATTRIBUTES: usize = 128;

/// Nesting allowed in a part. SpreadsheetML stays under a dozen levels; the tree is dropped and
/// walked recursively, so an unbounded depth overflows the stack and aborts the process.
const MAX_DEPTH: usize = 64;

/// A cell as POI types it. The Finary import reads `Other` and `Formula` as blank.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// STRING; None when POI throws reading it (a shared-string index out of range).
    Text(Option<String>),
    /// NUMERIC; None when Double.parseDouble throws on the stored value.
    Number(Option<JavaDouble>),
    /// BLANK, BOOLEAN or ERROR, with the value stored in the file; None for a blank.
    Other(Option<String>),
    /// FORMULA, with its stored result; None when the program that wrote the file computed none.
    Formula(Option<String>),
}

#[derive(Debug, Default)]
pub struct Sheet {
    rows: BTreeMap<u32, BTreeMap<u32, Cell>>,
}

impl Sheet {
    /// The rows the sheet has below its first line, in order. Never count up to the last index: one
    /// row can claim to be the four billionth.
    pub fn rows_below_header(&self) -> impl Iterator<Item = &BTreeMap<u32, Cell>> {
        self.rows.range(1..).map(|(_, row)| row)
    }

    /// The rows the sheet has, in order.
    pub fn rows(&self) -> impl Iterator<Item = &BTreeMap<u32, Cell>> {
        self.rows.values()
    }
}

pub struct Workbook {
    sheets: Vec<(String, Sheet)>,
}

impl Workbook {
    /// Workbook.getSheet: the first sheet whose name equals this one ignoring case.
    pub fn sheet(&self, name: &str) -> Option<&Sheet> {
        self.sheets
            .iter()
            .find(|(n, _)| super::java_equals_ignore_case(n, name))
            .map(|(_, s)| s)
    }

    /// The workbook's only sheet, None when it has several.
    pub fn only_sheet(&self) -> Option<&Sheet> {
        match self.sheets.as_slice() {
            [(_, sheet)] => Some(sheet),
            _ => None,
        }
    }
}

/// Not a readable XLSX package.
#[derive(Debug)]
pub struct Invalid;

impl<E: std::error::Error> From<E> for Invalid {
    fn from(_: E) -> Self {
        Invalid
    }
}

#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Child>,
}

#[derive(Debug)]
enum Child {
    Node(Node),
    Text(String),
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|c| match c {
            Child::Node(n) => Some(n),
            Child::Text(_) => None,
        })
    }

    fn child(&self, name: &str) -> Option<&Node> {
        self.nodes().find(|n| n.name == name)
    }

    fn descendants<'a>(&'a self, name: &'a str, out: &mut Vec<&'a Node>) {
        for n in self.nodes() {
            if n.name == name {
                out.push(n);
            } else {
                n.descendants(name, out);
            }
        }
    }

    fn text(&self) -> String {
        self.children
            .iter()
            .filter_map(|c| match c {
                Child::Text(t) => Some(t.as_str()),
                Child::Node(_) => None,
            })
            .collect()
    }
}

fn element(e: &BytesStart<'_>) -> Result<Node, Invalid> {
    let mut attrs = Vec::new();
    for attr in e.attributes() {
        let attr = attr?;
        if attrs.len() == MAX_ATTRIBUTES {
            return Err(Invalid);
        }
        attrs.push((
            attr.key.local_name().as_ref().to_owned(),
            attr.normalized_value(XmlVersion::Implicit1_0)?.into_owned(),
        ));
    }
    Ok(Node {
        name: e.local_name().as_ref().to_owned(),
        attrs,
        children: Vec::new(),
    })
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

/// The elements still open in a part, each with what was live before it started.
struct Tree<'t> {
    stack: Vec<(Node, usize)>,
    live: usize,
    take: &'t mut Take<'t>,
}

/// Sees each element as it closes, with its depth (the document element is 1) and its parent's name.
/// None keeps it out of the tree.
type Take<'t> = dyn FnMut(usize, &str, Node) -> Result<Option<Node>, Invalid> + 't;

impl Tree<'_> {
    fn spend(&mut self, nodes: usize) -> Result<(), Invalid> {
        self.live += nodes;
        (self.live <= MAX_LIVE_NODES).then_some(()).ok_or(Invalid)
    }

    fn open(&mut self, e: &BytesStart<'_>) -> Result<(), Invalid> {
        if self.stack.len() > MAX_DEPTH {
            return Err(Invalid);
        }
        let node = element(e)?;
        let before = self.live;
        self.spend(1 + node.attrs.len())?;
        self.stack.push((node, before));
        Ok(())
    }

    fn close(&mut self) -> Result<(), Invalid> {
        let (node, before) = self.stack.pop().ok_or(Invalid)?;
        let depth = self.stack.len();
        let (parent, _) = self.stack.last_mut().ok_or(Invalid)?;
        match (self.take)(depth, &parent.name, node)? {
            Some(node) => parent.children.push(Child::Node(node)),
            None => self.live = before,
        }
        Ok(())
    }

    fn text(&mut self, text: String) -> Result<(), Invalid> {
        let (top, _) = self.stack.last_mut().ok_or(Invalid)?;
        if let Some(Child::Text(t)) = top.children.last_mut() {
            t.push_str(&text);
            return Ok(());
        }
        top.children.push(Child::Text(text));
        self.spend(1)
    }
}

/// The document element of an XML part.
fn parse_xml(bytes: &[u8]) -> Result<Node, Invalid> {
    parse_taking(bytes, &mut |_, _, node| Ok(Some(node)))
}

/// `parse_xml`, without the elements `take` keeps for itself.
fn parse_taking<'t>(bytes: &[u8], take: &'t mut Take<'t>) -> Result<Node, Invalid> {
    let mut reader = Reader::from_reader(bytes);
    let mut tree = Tree {
        stack: vec![(Node::default(), 0)],
        live: 0,
        take,
    };
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => tree.open(&e)?,
            Event::Empty(e) => {
                tree.open(&e)?;
                tree.close()?;
            }
            Event::End(_) => tree.close()?,
            Event::Text(t) => tree.text(t.xml10_content().into_owned())?,
            Event::CData(t) => tree.text(t.into_inner().into_owned())?,
            Event::GeneralRef(r) => {
                let c = match r.resolve_char_ref()? {
                    Some(c) => c,
                    None => entity(&r.into_inner()).ok_or(Invalid)?,
                };
                tree.text(c.to_string())?;
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    let (root, _) = tree.stack.pop().ok_or(Invalid)?;
    if !tree.stack.is_empty() {
        return Err(Invalid);
    }
    root.children
        .into_iter()
        .find_map(|c| match c {
            Child::Node(n) => Some(n),
            Child::Text(_) => None,
        })
        .ok_or(Invalid)
}

struct Package {
    archive: zip::ZipArchive<Cursor<Vec<u8>>>,
    /// What is left of MAX_INFLATED_BYTES.
    room: u64,
}

impl Package {
    fn open(bytes: &[u8]) -> Result<Self, Invalid> {
        Ok(Self {
            archive: zip::ZipArchive::new(Cursor::new(bytes.to_vec()))?,
            room: MAX_INFLATED_BYTES,
        })
    }

    fn inflate(&mut self, path: &str) -> Result<Option<Vec<u8>>, Invalid> {
        let mut entry = match self.archive.by_name(path) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(_) => return Err(Invalid),
        };
        let mut bytes = Vec::new();
        (&mut entry).take(self.room + 1).read_to_end(&mut bytes)?;
        let inflated = bytes.len() as u64;
        if inflated > self.room {
            return Err(Invalid);
        }
        self.room -= inflated;
        Ok(Some(bytes))
    }

    fn part(&mut self, path: &str) -> Result<Option<Node>, Invalid> {
        let bytes = self.inflate(path)?;
        bytes.map(|bytes| parse_xml(&bytes)).transpose()
    }

    /// Relationship id to (type, resolved part path) of a part.
    fn relationships(
        &mut self,
        source: &str,
    ) -> Result<HashMap<String, (String, String)>, Invalid> {
        let (dir, file) = source.rsplit_once('/').unwrap_or(("", source));
        let rels_path = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let mut out = HashMap::new();
        if let Some(rels) = self.part(&rels_path)? {
            for rel in rels.nodes().filter(|n| n.name == "Relationship") {
                let (Some(id), Some(target)) = (rel.attr("Id"), rel.attr("Target")) else {
                    continue;
                };
                let kind = rel.attr("Type").unwrap_or_default().to_owned();
                out.insert(id.to_owned(), (kind, resolve(dir, target)));
            }
        }
        Ok(out)
    }
}

fn resolve(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if let Some(absolute) = target.strip_prefix('/') {
        return normalize(absolute.split('/').collect());
    } else {
        dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    parts.extend(target.split('/'));
    normalize(parts)
}

fn normalize(parts: Vec<&str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    for p in parts {
        match p {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    out.join("/")
}

/// XSSFRichTextString.utfDecode: _xHHHH_ escapes back to their character.
fn utf_decode(value: String) -> String {
    if !value.contains("_x") {
        return value;
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value.as_str();
    while let Some(i) = rest.find("_x") {
        let candidate = rest.get(i + 2..i + 7);
        match candidate {
            Some(c) if c.ends_with('_') && c[..4].bytes().all(|b| b.is_ascii_hexdigit()) => {
                out.push_str(&rest[..i]);
                let code = u32::from_str_radix(&c[..4], 16).unwrap_or(0xFFFD);
                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                rest = &rest[i + 7..];
            }
            _ => {
                out.push_str(&rest[..i + 2]);
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// XSSFRichTextString.getString: the plain text, or the runs' texts joined (phonetic runs aside).
fn rich_text(node: &Node) -> String {
    let runs: Vec<&Node> = node.nodes().filter(|n| n.name == "r").collect();
    let text = if runs.is_empty() {
        node.child("t").map(Node::text).unwrap_or_default()
    } else {
        runs.iter()
            .filter_map(|r| r.child("t"))
            .map(Node::text)
            .collect()
    };
    utf_decode(text)
}

/// CellReference column index of "AB12".
fn column_of(reference: &str) -> Option<u32> {
    let letters: String = reference
        .trim_start_matches('$')
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    if letters.is_empty() {
        return None;
    }
    let mut col: u32 = 0;
    for c in letters.chars() {
        col = col
            .checked_mul(26)?
            .checked_add(u32::from(c.to_ascii_uppercase() as u8 - b'A') + 1)?;
    }
    Some(col - 1)
}

/// The shared strings of a package, and what its sheets may still keep.
struct Shared {
    strings: Vec<String>,
    entries: usize,
    copies: usize,
}

impl Shared {
    fn new() -> Self {
        Self {
            strings: Vec::new(),
            entries: MAX_ENTRIES,
            copies: MAX_SHARED_COPIES,
        }
    }

    fn entry(&mut self) -> Result<(), Invalid> {
        self.entries = self.entries.checked_sub(1).ok_or(Invalid)?;
        Ok(())
    }

    fn copy(&mut self, index: usize) -> Result<Option<String>, Invalid> {
        let Some(text) = self.strings.get(index) else {
            return Ok(None);
        };
        self.copies = self.copies.checked_sub(text.len()).ok_or(Invalid)?;
        Ok(Some(text.clone()))
    }

    /// Reads the `si` of a shared string table one at a time.
    fn read_table(&mut self, bytes: &[u8]) -> Result<(), Invalid> {
        parse_taking(bytes, &mut |depth, _, node| {
            if depth != 2 {
                return Ok(Some(node));
            }
            if node.name == "si" {
                self.entry()?;
                self.strings.push(rich_text(&node));
            }
            Ok(None)
        })?;
        Ok(())
    }
}

fn cell(c: &Node, shared: &mut Shared) -> Result<Cell, Invalid> {
    let v = c.child("v").map(Node::text);
    let kind = c.attr("t").unwrap_or("n");
    if c.child("f").is_some() {
        // An empty text is a result, an empty number is none.
        let result = v.filter(|v| kind == "str" || !v.trim().is_empty());
        return Ok(Cell::Formula(result));
    }
    Ok(match kind {
        "n" => match v {
            Some(v) => Cell::Number(java_double::parse(&v)),
            None => Cell::Other(None),
        },
        "s" => Cell::Text(match v.and_then(|v| v.trim().parse::<usize>().ok()) {
            Some(index) => shared.copy(index)?,
            None => None,
        }),
        "inlineStr" => Cell::Text(Some(c.child("is").map(rich_text).unwrap_or_default())),
        "str" => Cell::Text(Some(v.unwrap_or_default())),
        _ => Cell::Other(v),
    })
}

/// Reads the rows of a worksheet one at a time. Nothing else in it is used (columns, links, rules).
fn sheet(bytes: &[u8], shared: &mut Shared) -> Result<Sheet, Invalid> {
    let mut rows = BTreeMap::new();
    let mut next_row: u32 = 0;
    parse_taking(bytes, &mut |depth, parent, row| {
        if depth == 1 || depth > 3 {
            return Ok(Some(row));
        }
        if depth == 2 || parent != "sheetData" || row.name != "row" {
            return Ok(None);
        }
        shared.entry()?;
        let index = row
            .attr("r")
            .and_then(|r| r.trim().parse::<u32>().ok())
            .and_then(|r| r.checked_sub(1))
            .unwrap_or(next_row);
        next_row = index.saturating_add(1);
        let mut cells = BTreeMap::new();
        let mut next_col: u32 = 0;
        for c in row.nodes().filter(|n| n.name == "c") {
            let col = c.attr("r").and_then(column_of).unwrap_or(next_col);
            next_col = col.saturating_add(1);
            shared.entry()?;
            cells.insert(col, cell(c, shared)?);
        }
        rows.insert(index, cells);
        Ok(None)
    })?;
    Ok(Sheet { rows })
}

const OFFICE_DOCUMENT: &str = "/officeDocument";

/// Reads an XLSX workbook (WorkbookFactory.create for the OOXML format).
pub fn read(bytes: &[u8]) -> Result<Workbook, Invalid> {
    let mut package = Package::open(bytes)?;
    let root = package.relationships("")?;
    let workbook_path = root
        .values()
        .find(|(kind, _)| kind.ends_with(OFFICE_DOCUMENT))
        .map(|(_, path)| path.clone())
        .ok_or(Invalid)?;
    let workbook = package.part(&workbook_path)?.ok_or(Invalid)?;
    if workbook.name != "workbook" {
        return Err(Invalid);
    }
    let rels = package.relationships(&workbook_path)?;
    let mut shared = Shared::new();
    let table = rels
        .values()
        .find(|(kind, _)| kind.ends_with("/sharedStrings"));
    if let Some((_, path)) = table
        && let Some(bytes) = package.inflate(path)?
    {
        shared.read_table(&bytes)?;
    }
    let mut entries = Vec::new();
    if let Some(list) = workbook.child("sheets") {
        let mut found = Vec::new();
        list.descendants("sheet", &mut found);
        for s in found {
            let name = s.attr("name").unwrap_or_default().to_owned();
            let path = s
                .attr("id")
                .and_then(|id| rels.get(id))
                .map(|(_, p)| p.clone());
            entries.push((name, path));
        }
    }
    let mut sheets = Vec::with_capacity(entries.len());
    for (name, path) in entries {
        let bytes = package.inflate(&path.ok_or(Invalid)?)?.ok_or(Invalid)?;
        sheets.push((name, sheet(&bytes, &mut shared)?));
    }
    Ok(Workbook { sheets })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_escapes_and_columns() {
        assert_eq!(utf_decode("a_x0041_b_x12".into()), "aAb_x12");
        assert_eq!(column_of("A1"), Some(0));
        assert_eq!(column_of("AB12"), Some(27));
        assert_eq!(
            resolve("xl", "worksheets/sheet1.xml"),
            "xl/worksheets/sheet1.xml"
        );
        assert_eq!(resolve("xl", "/xl/worksheets/s.xml"), "xl/worksheets/s.xml");
        assert_eq!(resolve("xl/a", "../b.xml"), "xl/b.xml");
    }

    #[test]
    fn rejects_what_is_not_a_package() {
        assert!(read(b"not a spreadsheet").is_err());
    }

    #[test]
    fn a_part_nested_deeper_than_any_workbook_is_refused() {
        let depth = 200_000;
        let nested = format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
        assert!(parse_xml(nested.as_bytes()).is_err());
        let workbook_like = format!("{}{}", "<a>".repeat(12), "</a>".repeat(12));
        assert!(parse_xml(workbook_like.as_bytes()).is_ok());
    }

    #[test]
    fn a_formula_keeps_its_stored_result_and_tells_when_it_has_none() {
        for (xml, read) in [
            (
                r#"<c><f>A1</f><v>250</v></c>"#,
                Cell::Formula(Some("250".into())),
            ),
            (r#"<c><f>A1</f><v></v></c>"#, Cell::Formula(None)),
            (r#"<c><f>A1</f></c>"#, Cell::Formula(None)),
            (
                r#"<c t="str"><f>A1</f><v></v></c>"#,
                Cell::Formula(Some(String::new())),
            ),
            (
                r#"<c t="e"><v>#REF!</v></c>"#,
                Cell::Other(Some("#REF!".into())),
            ),
            (r#"<c s="1"/>"#, Cell::Other(None)),
        ] {
            let node = parse_xml(xml.as_bytes()).expect("a cell");
            let read_as = cell(&node, &mut Shared::new()).expect("a readable cell");
            assert_eq!(read_as, read, "{xml}");
        }
    }

    fn package(parts: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .expect("start the entry");
            zip.write_all(content).expect("write the entry");
        }
        zip.finish().expect("finish the archive").into_inner()
    }

    #[test]
    fn the_parts_of_a_package_share_one_inflated_size_budget() {
        let filler = format!("<a>{}</a>", "x".repeat(20 * 1024 * 1024));
        let bytes = package(&[
            ("_rels/.rels", filler.as_bytes()),
            ("xl/workbook.xml", filler.as_bytes()),
        ]);
        let mut package = Package::open(&bytes).expect("a zip archive");
        assert!(package.part("_rels/.rels").is_ok());
        assert!(package.part("xl/workbook.xml").is_err());
    }

    #[test]
    fn a_part_that_inflates_into_a_huge_tree_is_refused() {
        // A 1 MiB part would otherwise weigh tens of megabytes, and 32 MiB over a gigabyte.
        for inner in ["<a/>", "<a>x</a>", r#"<a b=""/>"#] {
            let part = format!("<r>{}</r>", inner.repeat(MAX_LIVE_NODES));
            assert!(parse_xml(part.as_bytes()).is_err(), "{inner}");
        }
        let attributes: String = (0..=MAX_ATTRIBUTES).map(|i| format!(" a{i}=''")).collect();
        assert!(parse_xml(format!("<r{attributes}/>").as_bytes()).is_err());
    }

    #[test]
    fn a_long_sheet_is_read_row_by_row() {
        let columns = r#"<c r="A1" t="s"><v>0</v></c><c r="B1"><v>12.5</v></c>"#;
        let rows = 100_000;
        let body = format!("<row>{columns}</row>").repeat(rows);
        // More nodes than MAX_LIVE_NODES, before the rows and in them.
        let links = "<hyperlink/>".repeat(MAX_LIVE_NODES + 1);
        let part = format!(
            "<worksheet><cols><col/></cols><sheetData>{body}</sheetData><hyperlinks>{links}</hyperlinks></worksheet>"
        );
        let mut shared = Shared::new();
        shared
            .read_table(
                b"<sst><si><t>PEA</t></si><si><r><t>Liv</t></r><r><t>ret</t></r></si></sst>",
            )
            .expect("a string table");
        assert_eq!(shared.strings, ["PEA", "Livret"]);

        let sheet = sheet(part.as_bytes(), &mut shared).expect("a long sheet");

        assert_eq!(sheet.rows().count(), rows);
        assert_eq!(sheet.rows_below_header().count(), rows - 1);
        let last = sheet.rows().last().expect("a row");
        assert_eq!(last[&0], Cell::Text(Some("PEA".into())));
        assert_eq!(last[&1], Cell::Number(java_double::parse("12.5")));
    }

    #[test]
    fn what_a_package_may_keep_is_bounded() {
        let row = r#"<row><c t="s"><v>0</v></c></row>"#;
        let part = |rows: usize| {
            let rows = row.repeat(rows);
            format!("<worksheet><sheetData>{rows}</sheetData></worksheet>").into_bytes()
        };
        let long = || Shared {
            strings: vec!["x".repeat(MAX_SHARED_COPIES / 4)],
            ..Shared::new()
        };
        assert!(sheet(&part(4), &mut long()).is_ok());
        assert!(
            sheet(&part(5), &mut long()).is_err(),
            "every cell copies the one long string"
        );
        let mut nearly_full = Shared {
            entries: 7,
            ..Shared::new()
        };
        assert!(sheet(&part(3), &mut nearly_full).is_ok());
        assert!(
            sheet(&part(1), &mut nearly_full).is_err(),
            "the sheets of a package share the budget"
        );
    }
}
