//! Renders an agent reply that carries a markdown table as Block Kit blocks,
//! so Slack draws the table natively instead of showing raw pipes. The text
//! around the table stays mrkdwn in section blocks.

use serde_json::{Map, Value, json};

/// Slack refuses a message with more blocks than this.
const MAX_BLOCKS: usize = 50;
/// Upper bound on a section block's text.
const MAX_SECTION_CHARS: usize = 3000;
/// Table block limits, the header row included in the row count.
const MAX_ROWS: usize = 100;
const MAX_COLUMNS: usize = 20;
const MAX_TABLE_CHARS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Table {
    header: Vec<String>,
    align: Vec<Align>,
    rows: Vec<Vec<String>>,
}

#[derive(Debug, PartialEq, Eq)]
enum Segment {
    Line(String),
    Table(Table),
}

/// Returns the blocks for `text`, or `None` when it holds no table Slack can
/// render and has no `footer`, in which case the caller posts plain text.
/// Slack allows one table per message, so only the first table that fits
/// becomes a table block and any other is shown as an aligned code block. A
/// `footer` closes the message as a context block, small and grey.
pub fn render(text: &str, footer: &str) -> Option<Vec<Value>> {
    let mut blocks = Vec::new();
    let mut pending = String::new();
    let mut rendered = false;
    for segment in split(text) {
        match segment {
            Segment::Line(line) => push_line(&mut pending, &line),
            Segment::Table(table) if !rendered && table.fits() => {
                rendered = true;
                sections(&pending, &mut blocks);
                pending.clear();
                blocks.push(table.block());
            }
            Segment::Table(table) => push_line(&mut pending, &table.code_block()),
        }
    }
    if !rendered && footer.is_empty() {
        return None;
    }
    sections(&pending, &mut blocks);
    if !footer.is_empty() {
        blocks.push(json!({
            "type": "context",
            "elements": [{"type": "plain_text", "text": footer, "emoji": false}],
        }));
    }
    (blocks.len() <= MAX_BLOCKS).then_some(blocks)
}

fn push_line(buf: &mut String, line: &str) {
    if !buf.is_empty() {
        buf.push('\n');
    }
    buf.push_str(line);
}

/// Cuts the reply into plain lines and GFM tables. Lines inside a fenced
/// code block are never read as a table.
fn split(text: &str) -> Vec<Segment> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut fenced = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && let Some((table, used)) = table_at(&lines[i..]) {
            out.push(Segment::Table(table));
            i += used;
            continue;
        }
        out.push(Segment::Line(line.to_string()));
        i += 1;
    }
    out
}

/// Reads a table starting at the first line: a header row, a delimiter row
/// with the same column count, then every following row up to a blank or
/// pipeless line. Returns the table and the number of lines it spans.
fn table_at(lines: &[&str]) -> Option<(Table, usize)> {
    let header = cells(lines.first()?)?;
    let align = delimiter(lines.get(1)?)?;
    if align.len() != header.len() {
        return None;
    }
    let mut rows = Vec::new();
    for line in &lines[2..] {
        if line.trim().is_empty() {
            break;
        }
        let Some(mut row) = cells(line) else { break };
        row.resize(header.len(), String::new());
        rows.push(row);
    }
    let used = rows.len() + 2;
    Some((
        Table {
            header,
            align,
            rows,
        },
        used,
    ))
}

/// Splits a row on unescaped pipes, dropping the optional outer pipes.
/// `None` when the line has no pipe at all.
fn cells(line: &str) -> Option<Vec<String>> {
    let mut parts = vec![String::new()];
    let mut chars = line.trim().chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                parts.last_mut()?.push('|');
                chars.next();
            }
            '|' => parts.push(String::new()),
            _ => parts.last_mut()?.push(c),
        }
    }
    if parts.len() == 1 {
        return None;
    }
    if parts.first().is_some_and(String::is_empty) {
        parts.remove(0);
    }
    if parts.len() > 1 && parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    Some(parts.into_iter().map(|p| p.trim().to_string()).collect())
}

fn delimiter(line: &str) -> Option<Vec<Align>> {
    cells(line)?
        .iter()
        .map(|cell| {
            let left = cell.starts_with(':');
            let right = cell.ends_with(':');
            let dashes = cell.trim_matches(':');
            if dashes.is_empty() || !dashes.chars().all(|c| c == '-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Align::Center,
                (false, true) => Align::Right,
                _ => Align::Left,
            })
        })
        .collect()
}

impl Table {
    fn fits(&self) -> bool {
        let chars: usize = std::iter::once(&self.header)
            .chain(&self.rows)
            .flatten()
            .map(|c| c.chars().count())
            .sum();
        self.header.len() <= MAX_COLUMNS && self.rows.len() < MAX_ROWS && chars <= MAX_TABLE_CHARS
    }

    fn block(&self) -> Value {
        let settings: Vec<Value> = self
            .align
            .iter()
            .map(|a| json!({"align": a.as_str(), "is_wrapped": true}))
            .collect();
        let rows: Vec<Value> = std::iter::once(row(&self.header, true))
            .chain(self.rows.iter().map(|r| row(r, false)))
            .collect();
        json!({"type": "table", "column_settings": settings, "rows": rows})
    }

    /// The fallback for a table Slack cannot take as a block: columns padded
    /// to equal width inside a code block, which keeps them lined up.
    fn code_block(&self) -> String {
        let mut widths: Vec<usize> = self.header.iter().map(|c| c.chars().count()).collect();
        for r in &self.rows {
            for (w, c) in widths.iter_mut().zip(r) {
                *w = (*w).max(c.chars().count());
            }
        }
        let line = |r: &[String]| {
            r.iter()
                .zip(&widths)
                .map(|(c, w)| format!("{c:<w$}"))
                .collect::<Vec<_>>()
                .join(" | ")
                .trim_end()
                .to_string()
        };
        let rule = widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("-|-");
        let mut out = vec!["```".to_string(), line(&self.header), rule];
        out.extend(self.rows.iter().map(|r| line(r)));
        out.push("```".to_string());
        out.join("\n")
    }
}

fn row(cells: &[String], header: bool) -> Value {
    Value::Array(cells.iter().map(|c| cell(c, header)).collect())
}

/// A plain body cell is `raw_text`. A header cell, or one carrying inline
/// markup, is `rich_text` so bold, code, links, and mentions survive.
fn cell(text: &str, header: bool) -> Value {
    if text.is_empty() {
        return json!({"type": "raw_text", "text": " "});
    }
    let parts = inline(text);
    if !header && matches!(parts.as_slice(), [Inline::Text { style, .. }] if style.is_plain()) {
        return json!({"type": "raw_text", "text": text});
    }
    let elements: Vec<Value> = parts.into_iter().map(|p| p.into_json(header)).collect();
    json!({
        "type": "rich_text",
        "elements": [{"type": "rich_text_section", "elements": elements}],
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Style {
    bold: bool,
    code: bool,
}

impl Style {
    const fn is_plain(self) -> bool {
        !self.bold && !self.code
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Inline {
    Text { text: String, style: Style },
    Link { url: String, text: String },
    User(String),
}

impl Inline {
    fn into_json(self, bold: bool) -> Value {
        let style = |s: Style| {
            let mut map = Map::new();
            if s.bold || bold {
                map.insert("bold".into(), Value::Bool(true));
            }
            if s.code {
                map.insert("code".into(), Value::Bool(true));
            }
            map
        };
        let (mut value, map) = match self {
            Self::Text { text, style: s } => (json!({"type": "text", "text": text}), style(s)),
            Self::Link { url, text } => {
                let mut v = json!({"type": "link", "url": url});
                if !text.is_empty() {
                    v["text"] = json!(text);
                }
                (v, style(Style::default()))
            }
            Self::User(id) => return json!({"type": "user", "user_id": id}),
        };
        if !map.is_empty() {
            value["style"] = Value::Object(map);
        }
        value
    }
}

/// Parses the inline markup an agent writes in a cell: `code`, *bold* or
/// **bold**, `<url|text>` and `[text](url)` links, and `<@U123>` mentions.
/// Anything else stays literal text.
fn inline(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((item, used)) = markup(rest) {
            if !plain.is_empty() {
                out.push(Inline::Text {
                    text: std::mem::take(&mut plain),
                    style: Style::default(),
                });
            }
            out.push(item);
            rest = &rest[used..];
        } else {
            plain.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    if !plain.is_empty() {
        out.push(Inline::Text {
            text: plain,
            style: Style::default(),
        });
    }
    out
}

/// Recognises one markup span at the start of `s`, returning it and the
/// bytes it spans.
fn markup(s: &str) -> Option<(Inline, usize)> {
    if let Some(body) = s.strip_prefix('`') {
        let end = body.find('`').filter(|&e| e > 0)?;
        return Some((
            Inline::Text {
                text: body[..end].to_string(),
                style: Style {
                    code: true,
                    ..Style::default()
                },
            },
            end + 2,
        ));
    }
    if s.starts_with('*') {
        let marker = if s.starts_with("**") { "**" } else { "*" };
        let body = &s[marker.len()..];
        let end = body.find(marker)?;
        let inner = &body[..end];
        if inner.is_empty() || inner.starts_with(' ') || inner.ends_with(' ') {
            return None;
        }
        return Some((
            Inline::Text {
                text: inner.to_string(),
                style: Style {
                    bold: true,
                    ..Style::default()
                },
            },
            end + 2 * marker.len(),
        ));
    }
    if let Some(body) = s.strip_prefix('<') {
        let end = body.find('>')?;
        let inner = &body[..end];
        if let Some(id) = inner.strip_prefix('@') {
            return Some((Inline::User(id.to_string()), end + 2));
        }
        if inner.starts_with("http://") || inner.starts_with("https://") {
            let (url, text) = inner.split_once('|').unwrap_or((inner, ""));
            return Some((
                Inline::Link {
                    url: url.to_string(),
                    text: text.to_string(),
                },
                end + 2,
            ));
        }
        return None;
    }
    if let Some(body) = s.strip_prefix('[') {
        let mid = body.find("](")?;
        let url_part = &body[mid + 2..];
        let end = url_part.find(')')?;
        let url = &url_part[..end];
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return None;
        }
        return Some((
            Inline::Link {
                url: url.to_string(),
                text: body[..mid].to_string(),
            },
            1 + mid + 2 + end + 1,
        ));
    }
    None
}

/// Appends `text` as mrkdwn section blocks, split on line boundaries so no
/// block passes the section limit. `expand` keeps Slack from folding a long
/// answer behind "See more".
fn sections(text: &str, blocks: &mut Vec<Value>) {
    let text = text.trim_matches('\n');
    if text.trim().is_empty() {
        return;
    }
    let mut chunk = String::new();
    let flush = |chunk: &mut String, blocks: &mut Vec<Value>| {
        if !chunk.trim().is_empty() {
            blocks.push(json!({
                "type": "section",
                "text": {"type": "mrkdwn", "text": std::mem::take(chunk)},
                "expand": true,
            }));
        }
        chunk.clear();
    };
    for line in text.lines() {
        let pieces = line_pieces(line);
        for piece in pieces {
            let extra = piece.chars().count() + usize::from(!chunk.is_empty());
            if chunk.chars().count() + extra > MAX_SECTION_CHARS {
                flush(&mut chunk, blocks);
            }
            push_line(&mut chunk, &piece);
        }
    }
    flush(&mut chunk, blocks);
}

/// Cuts a line longer than a section into section-sized pieces.
fn line_pieces(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= MAX_SECTION_CHARS {
        return vec![line.to_string()];
    }
    chars
        .chunks(MAX_SECTION_CHARS)
        .map(|c| c.iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = "*Summary* - two pods restart.\n\n| Pod | Restarts | Status |\n|:----|----:|:---:|\n| api-0 | 12 | `CrashLoopBackOff` |\n| api-1 | 3 |\n\n*Confidence* - high.";

    #[test]
    fn footer_closes_the_message_as_a_context_block() {
        let blocks = render("*Summary* all good", "model-a").unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["text"]["text"], "*Summary* all good");
        assert_eq!(blocks[0]["expand"], true);
        assert_eq!(blocks[1]["type"], "context");
        assert_eq!(blocks[1]["elements"][0]["text"], "model-a");

        let blocks = render(REPLY, "model-a").unwrap();
        assert!(blocks.iter().any(|b| b["type"] == "table"));
        assert_eq!(blocks.last().unwrap()["type"], "context");
    }

    #[test]
    fn plain_text_has_no_blocks() {
        assert_eq!(render("*Summary* - all good.\nno table here", ""), None);
        assert_eq!(render("a | b\nnot a delimiter", ""), None);
    }

    #[test]
    fn table_becomes_a_table_block_between_sections() {
        let blocks = render(REPLY, "").unwrap();
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0]["type"], "section");
        assert_eq!(blocks[0]["text"]["type"], "mrkdwn");
        assert_eq!(blocks[0]["text"]["text"], "*Summary* - two pods restart.");
        assert_eq!(blocks[2]["text"]["text"], "*Confidence* - high.");

        let table = &blocks[1];
        assert_eq!(table["type"], "table");
        let settings = table["column_settings"].as_array().unwrap();
        assert_eq!(settings[0]["align"], "left");
        assert_eq!(settings[1]["align"], "right");
        assert_eq!(settings[2]["align"], "center");
        assert_eq!(settings[0]["is_wrapped"], true);

        let rows = table["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        let header = &rows[0][0];
        assert_eq!(header["type"], "rich_text");
        assert_eq!(header["elements"][0]["elements"][0]["text"], "Pod");
        assert_eq!(header["elements"][0]["elements"][0]["style"]["bold"], true);
        assert_eq!(rows[1][0], json!({"type": "raw_text", "text": "api-0"}));
        let code = &rows[1][2]["elements"][0]["elements"][0];
        assert_eq!(code["text"], "CrashLoopBackOff");
        assert_eq!(code["style"]["code"], true);
        assert_eq!(rows[2].as_array().unwrap().len(), 3);
        assert_eq!(rows[2][2], json!({"type": "raw_text", "text": " "}));
    }

    #[test]
    fn rows_without_outer_pipes_and_escaped_pipes() {
        let blocks = render("a | b\n--- | ---\nx \\| y | z", "").unwrap();
        let rows = blocks[0]["rows"].as_array().unwrap();
        assert_eq!(rows[1][0]["text"], "x | y");
        assert_eq!(rows[1][1]["text"], "z");
    }

    #[test]
    fn header_and_delimiter_must_agree() {
        assert_eq!(render("| a | b |\n|---|\n| 1 | 2 |", ""), None);
        assert_eq!(render("| a |\n| x |", ""), None);
    }

    #[test]
    fn tables_in_code_fences_stay_text() {
        assert_eq!(render("```\n| a | b |\n|---|---|\n```", ""), None);
    }

    #[test]
    fn second_table_falls_back_to_a_code_block() {
        let text = "| a | b |\n|---|---|\n| 1 | 2 |\n\n| name | v |\n|---|---|\n| long-name | 1 |";
        let blocks = render(text, "").unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "table");
        assert_eq!(
            blocks[1]["text"]["text"],
            "```\nname      | v\n----------|--\nlong-name | 1\n```"
        );
    }

    #[test]
    fn oversized_table_falls_back_and_yields_no_blocks() {
        let mut text = String::from("| n |\n|---|\n");
        for i in 0..MAX_ROWS {
            text.push_str("| ");
            text.push_str(&i.to_string());
            text.push_str(" |\n");
        }
        assert_eq!(render(&text, ""), None);

        let wide = format!(
            "{}\n{}",
            "|c".repeat(MAX_COLUMNS + 1) + "|",
            "|-".repeat(MAX_COLUMNS + 1) + "|"
        );
        assert_eq!(render(&wide, ""), None);
    }

    #[test]
    fn inline_markup_in_cells() {
        let parts = inline(
            "see <https://example.com|docs> or [run](https://example.com/r) by <@U123> **now** *x*",
        );
        assert_eq!(
            parts,
            vec![
                Inline::Text {
                    text: "see ".into(),
                    style: Style::default()
                },
                Inline::Link {
                    url: "https://example.com".into(),
                    text: "docs".into()
                },
                Inline::Text {
                    text: " or ".into(),
                    style: Style::default()
                },
                Inline::Link {
                    url: "https://example.com/r".into(),
                    text: "run".into()
                },
                Inline::Text {
                    text: " by ".into(),
                    style: Style::default()
                },
                Inline::User("U123".into()),
                Inline::Text {
                    text: " ".into(),
                    style: Style::default()
                },
                Inline::Text {
                    text: "now".into(),
                    style: Style {
                        bold: true,
                        code: false
                    }
                },
                Inline::Text {
                    text: " ".into(),
                    style: Style::default()
                },
                Inline::Text {
                    text: "x".into(),
                    style: Style {
                        bold: true,
                        code: false
                    }
                },
            ]
        );
        assert_eq!(
            inline("2 * 3 * 4 and `` and <#C1>"),
            vec![Inline::Text {
                text: "2 * 3 * 4 and `` and <#C1>".into(),
                style: Style::default()
            }]
        );
    }

    #[test]
    fn link_and_mention_cells_render_as_rich_text() {
        let link = cell("<https://example.com>", false);
        assert_eq!(
            link["elements"][0]["elements"][0],
            json!({"type": "link", "url": "https://example.com"})
        );
        let user = cell("<@U1>", true);
        assert_eq!(
            user["elements"][0]["elements"][0],
            json!({"type": "user", "user_id": "U1"})
        );
    }

    #[test]
    fn long_text_splits_into_sections() {
        let line = "x".repeat(MAX_SECTION_CHARS + 10);
        let text = format!("{line}\nshort\n| a |\n|---|\n| 1 |");
        let blocks = render(&text, "").unwrap();
        assert_eq!(blocks.len(), 3);
        assert_eq!(
            blocks[0]["text"]["text"].as_str().unwrap().chars().count(),
            MAX_SECTION_CHARS
        );
        assert_eq!(blocks[1]["text"]["text"], "xxxxxxxxxx\nshort");
        assert_eq!(blocks[2]["type"], "table");
    }

    #[test]
    fn too_many_blocks_yields_none() {
        let filler = "y".repeat(MAX_SECTION_CHARS);
        let mut text = String::from("| a |\n|---|\n| 1 |\n");
        for _ in 0..MAX_BLOCKS {
            text.push_str(&filler);
            text.push('\n');
        }
        assert_eq!(render(&text, ""), None);
    }
}
