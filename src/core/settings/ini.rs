//! In-place editing of the INI-like config file.
//!
//! [`IniDoc`] keeps every line of the file verbatim (text and line ending), so comments, blank
//! lines, key order, unknown keys and CRLF files survive an edit untouched. Only the value of
//! the line being changed is rewritten, and a trailing comment on that line is kept.
//!
//! Line syntax follows `config.rs`: `#` or `;` start a comment line, `[name]` opens a section,
//! `key = value` assigns, a value is a quoted string or a bare token ending at whitespace or
//! `;`. Keys written before the first header belong to no section and are never matched.

/// One line of the file, without its line ending.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    text: String,
    /// `"\n"`, `"\r\n"`, or `""` for a last line without a terminator.
    eol: String,
}

/// What a line is, for the purposes of editing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Blank,
    Comment,
    Header(String),
    /// `key = value`; the value occupies `text[start..end]`.
    Assign {
        key: String,
        start: usize,
        end: usize,
    },
    /// Anything else (a line `config.rs` would reject).
    Junk,
}

/// An assignment found in a section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Index of the line in the document.
    pub line: usize,
    /// The key as written.
    pub key: String,
    /// The value token as written (quotes included).
    pub value: String,
}

impl Entry {
    /// The value with quotes and escapes resolved.
    pub fn plain(&self) -> String {
        unquote(&self.value)
    }
}

/// A config file held as lines.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IniDoc {
    bom: bool,
    lines: Vec<Line>,
}

struct Scanned {
    kind: Kind,
    /// Section in effect at this line (`None` before the first header).
    section: Option<String>,
}

impl IniDoc {
    /// Splits `text` into lines. [`IniDoc::text`] gives back exactly `text` until edited.
    pub fn parse(text: &str) -> IniDoc {
        let (bom, body) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let lines = body
            .split_inclusive('\n')
            .map(|piece| {
                let (text, eol) = match piece.strip_suffix("\r\n") {
                    Some(t) => (t, "\r\n"),
                    None => match piece.strip_suffix('\n') {
                        Some(t) => (t, "\n"),
                        None => (piece, ""),
                    },
                };
                Line {
                    text: text.to_string(),
                    eol: eol.to_string(),
                }
            })
            .collect();
        IniDoc { bom, lines }
    }

    /// The file text.
    pub fn text(&self) -> String {
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        for line in &self.lines {
            out.push_str(&line.text);
            out.push_str(&line.eol);
        }
        out
    }

    /// Every distinct section name, in order of first appearance.
    pub fn sections(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for line in self.scan() {
            if let Kind::Header(name) = line.kind {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    }

    /// Whether a `[section]` header exists.
    pub fn has_section(&self, section: &str) -> bool {
        self.sections().iter().any(|s| s == section)
    }

    /// Every assignment inside `section` (across repeated headers), in file order.
    pub fn entries(&self, section: &str) -> Vec<Entry> {
        let mut out = Vec::new();
        for (index, line) in self.scan().into_iter().enumerate() {
            if line.section.as_deref() != Some(section) {
                continue;
            }
            if let Kind::Assign { key, start, end } = line.kind {
                let value = self.lines[index].text[start..end].to_string();
                out.push(Entry {
                    line: index,
                    key,
                    value,
                });
            }
        }
        out
    }

    /// The raw value of `key` in `section`; the last assignment wins, as in `config.rs`.
    pub fn get(&self, section: &str, key: &str) -> Option<String> {
        self.entries(section)
            .into_iter()
            .rev()
            .find(|e| e.key == key)
            .map(|e| e.value)
    }

    /// Sets `key` to `literal` (already quoted when it is text). Rewrites the value of the last
    /// existing assignment in place; otherwise adds the line after the last assignment of the
    /// section's last block, or creates the section at the end of the file.
    pub fn set(&mut self, section: &str, key: &str, literal: &str) {
        if let Some(entry) = self
            .entries(section)
            .into_iter()
            .rev()
            .find(|e| e.key == key)
        {
            self.replace_value(entry.line, literal);
            return;
        }
        let new_line = format!("{key} = {literal}");
        match self.insertion_point(section) {
            Some(at) => self.insert_line(at, new_line),
            None => self.append_section(section, new_line),
        }
    }

    /// Removes every assignment of `key` in `section`. Returns how many lines went away.
    pub fn unset(&mut self, section: &str, key: &str) -> usize {
        let lines: Vec<usize> = self
            .entries(section)
            .into_iter()
            .filter(|e| e.key == key)
            .map(|e| e.line)
            .collect();
        for &line in lines.iter().rev() {
            self.lines.remove(line);
        }
        lines.len()
    }

    /// Renames every `[old]` header to `[new]`; the rest of each header line stays as written.
    pub fn rename_section(&mut self, old: &str, new: &str) {
        for line in &mut self.lines {
            if !matches!(classify(&line.text), Kind::Header(name) if name == old) {
                continue;
            }
            let open = line.text.find('[').map_or(0, |i| i + 1);
            let close = line.text.find(']').unwrap_or(line.text.len());
            line.text = format!("{}{new}{}", &line.text[..open], &line.text[close..]);
        }
    }

    /// Removes every block of `section`: the header, its lines down to the last assignment and
    /// the blank lines after it. Comments written right above the next header stay, since they
    /// describe that one.
    pub fn remove_section(&mut self, section: &str) {
        loop {
            let scanned = self.scan();
            let Some(header) = scanned
                .iter()
                .position(|l| matches!(&l.kind, Kind::Header(n) if n == section))
            else {
                return;
            };
            let next = scanned[header + 1..]
                .iter()
                .position(|l| matches!(l.kind, Kind::Header(_)))
                .map_or(scanned.len(), |i| header + 1 + i);
            let body = scanned[header + 1..next]
                .iter()
                .rposition(|l| !matches!(l.kind, Kind::Blank | Kind::Comment))
                .map_or(header, |i| header + 1 + i);
            let blanks = scanned[body + 1..next]
                .iter()
                .take_while(|l| l.kind == Kind::Blank)
                .count();
            self.lines.drain(header..body + 1 + blanks);
        }
    }

    /// Removes one line by index (as given in [`Entry::line`]).
    pub fn remove_line(&mut self, line: usize) {
        if line < self.lines.len() {
            self.lines.remove(line);
        }
    }

    fn scan(&self) -> Vec<Scanned> {
        let mut section: Option<String> = None;
        let mut out = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let kind = classify(&line.text);
            if let Kind::Header(name) = &kind {
                section = Some(name.clone());
            }
            out.push(Scanned {
                kind,
                section: section.clone(),
            });
        }
        out
    }

    fn eol(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.eol.as_str())
            .find(|e| !e.is_empty())
            .unwrap_or("\n")
            .to_string()
    }

    fn replace_value(&mut self, index: usize, literal: &str) {
        let Kind::Assign { start, end, .. } = classify(&self.lines[index].text) else {
            return;
        };
        let text = &self.lines[index].text;
        let gap = if start == end && !text[..start].ends_with(char::is_whitespace) {
            " "
        } else {
            ""
        };
        self.lines[index].text = format!("{}{gap}{literal}{}", &text[..start], &text[end..]);
    }

    /// Index where a new assignment of `section` goes, or `None` if there is no such header.
    fn insertion_point(&self, section: &str) -> Option<usize> {
        let scanned = self.scan();
        let header = scanned
            .iter()
            .rposition(|l| matches!(&l.kind, Kind::Header(n) if n == section))?;
        let end = scanned[header + 1..]
            .iter()
            .position(|l| matches!(l.kind, Kind::Header(_)))
            .map_or(scanned.len(), |i| header + 1 + i);
        let last_assign = scanned[header + 1..end]
            .iter()
            .rposition(|l| matches!(l.kind, Kind::Assign { .. }));
        Some(header + 1 + last_assign.map_or(0, |i| i + 1))
    }

    fn insert_line(&mut self, at: usize, text: String) {
        let mut eol = self.eol();
        if at > 0 && self.lines[at - 1].eol.is_empty() {
            // The file had no final newline: keep it that way after the new last line.
            self.lines[at - 1].eol = eol.clone();
            eol = String::new();
        }
        self.lines.insert(at, Line { text, eol });
    }

    fn append_section(&mut self, section: &str, assignment: String) {
        let eol = self.eol();
        if let Some(last) = self.lines.last_mut() {
            if last.eol.is_empty() {
                last.eol = eol.clone();
            }
            if !last.text.trim().is_empty() {
                self.lines.push(Line {
                    text: String::new(),
                    eol: eol.clone(),
                });
            }
        }
        self.lines.push(Line {
            text: format!("[{section}]"),
            eol: eol.clone(),
        });
        self.lines.push(Line {
            text: assignment,
            eol,
        });
    }
}

fn classify(text: &str) -> Kind {
    let line = text.trim();
    if line.is_empty() {
        return Kind::Blank;
    }
    if line.starts_with(['#', ';']) {
        return Kind::Comment;
    }
    if let Some(rest) = line.strip_prefix('[') {
        return match rest.find(']') {
            Some(end) => Kind::Header(rest[..end].trim().to_string()),
            None => Kind::Junk,
        };
    }
    let Some(eq) = text.find('=') else {
        return Kind::Junk;
    };
    let key = text[..eq].trim();
    if key.is_empty() {
        return Kind::Junk;
    }
    let after = &text[eq + 1..];
    let start = text.len() - after.trim_start().len();
    let end = value_end(text, start);
    Kind::Assign {
        key: key.to_string(),
        start,
        end,
    }
}

/// End of the value that starts at `start`: the closing quote of a string, or the end of a bare
/// token (whitespace or `;`).
fn value_end(text: &str, start: usize) -> usize {
    let rest = &text[start..];
    if let Some(body) = rest.strip_prefix('"') {
        let mut chars = body.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return start + 1 + i + 1,
                '\\' => {
                    chars.next();
                }
                _ => {}
            }
        }
        return text.len();
    }
    start
        + rest
            .find(|c: char| c.is_whitespace() || c == ';')
            .unwrap_or(rest.len())
}

/// Resolves a value token: quotes removed and `\" \\ \n \t \r` unescaped. Bare tokens are
/// returned as they are.
pub fn unquote(raw: &str) -> String {
    let Some(body) = raw.strip_prefix('"') else {
        return raw.to_string();
    };
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => break,
            },
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_a_section_keeps_its_lines_and_what_follows_the_header() {
        let mut doc = IniDoc::parse("[profile.a] ; mine\ncommand = \"x\"\n[b]\nk = 1\n");
        doc.rename_section("profile.a", "profile.Dev box");
        assert_eq!(
            doc.text(),
            "[profile.Dev box] ; mine\ncommand = \"x\"\n[b]\nk = 1\n"
        );
    }

    #[test]
    fn removing_a_section_takes_its_block_and_leaves_the_next_headers_comment() {
        let text =
            "# top\n[a]\nk = 1\n\n[profile.x]\n# note\ncommand = \"c\"\n\n# about b\n[b]\nk = 2\n";
        let mut doc = IniDoc::parse(text);
        doc.remove_section("profile.x");
        assert_eq!(doc.text(), "# top\n[a]\nk = 1\n\n# about b\n[b]\nk = 2\n");
        doc.remove_section("b");
        assert_eq!(doc.text(), "# top\n[a]\nk = 1\n\n# about b\n");
        doc.remove_section("missing");
        assert_eq!(doc.text(), "# top\n[a]\nk = 1\n\n# about b\n");
    }

    const SAMPLE: &str = "\
# my config
[font]
# preferred family
family = \"Fira Code\"   # my favourite
size = 12

[cursor]
style = bar
";

    #[test]
    fn unedited_text_round_trips_exactly() {
        for text in [
            "",
            "\n",
            "[a]",
            "[a]\nk = v",
            SAMPLE,
            "[a]\r\nk = v\r\n\r\n; c\r\n",
            "\u{feff}[a]\nk = v\n",
            "[a]\nk = v\r\nj = w\n",
        ] {
            assert_eq!(IniDoc::parse(text).text(), text, "{text:?}");
        }
    }

    #[test]
    fn get_returns_raw_value_without_trailing_comment() {
        let doc = IniDoc::parse(SAMPLE);
        assert_eq!(doc.get("font", "family").as_deref(), Some("\"Fira Code\""));
        assert_eq!(doc.get("font", "size").as_deref(), Some("12"));
        assert_eq!(doc.get("cursor", "style").as_deref(), Some("bar"));
        assert_eq!(doc.get("cursor", "blink"), None);
        assert_eq!(doc.get("window", "cols"), None);
    }

    #[test]
    fn set_rewrites_the_value_and_keeps_comments_and_spacing() {
        let mut doc = IniDoc::parse(SAMPLE);
        doc.set("font", "family", "\"Consolas\"");
        doc.set("font", "size", "14");
        let expected = SAMPLE
            .replace("\"Fira Code\"", "\"Consolas\"")
            .replace("size = 12", "size = 14");
        assert_eq!(doc.text(), expected);
    }

    #[test]
    fn set_adds_a_missing_key_after_the_last_assignment_of_the_section() {
        let mut doc = IniDoc::parse(SAMPLE);
        doc.set("font", "fallback", "\"Consolas\"");
        let expected = SAMPLE.replace("size = 12\n", "size = 12\nfallback = \"Consolas\"\n");
        assert_eq!(doc.text(), expected);
    }

    #[test]
    fn set_adds_a_key_to_a_section_that_only_has_comments() {
        let mut doc = IniDoc::parse("[cursor]\n# nothing yet\n\n[shell]\nprogram = x\n");
        doc.set("cursor", "blink", "false");
        assert_eq!(
            doc.text(),
            "[cursor]\nblink = false\n# nothing yet\n\n[shell]\nprogram = x\n"
        );
    }

    #[test]
    fn set_creates_a_missing_section_at_the_end_with_a_separating_blank_line() {
        let mut doc = IniDoc::parse(SAMPLE);
        doc.set("window", "cols", "100");
        assert_eq!(doc.text(), format!("{SAMPLE}\n[window]\ncols = 100\n"));
    }

    #[test]
    fn set_on_an_empty_or_missing_file_creates_the_section() {
        let mut doc = IniDoc::parse("");
        doc.set("font", "size", "13");
        assert_eq!(doc.text(), "[font]\nsize = 13\n");
        doc.set("font", "family", "\"X\"");
        assert_eq!(doc.text(), "[font]\nsize = 13\nfamily = \"X\"\n");
    }

    #[test]
    fn set_fixes_a_missing_final_newline() {
        let mut doc = IniDoc::parse("[font]\nsize = 12");
        doc.set("window", "cols", "90");
        assert_eq!(doc.text(), "[font]\nsize = 12\n\n[window]\ncols = 90\n");
        let mut doc = IniDoc::parse("[font]\nsize = 12");
        doc.set("font", "family", "\"X\"");
        assert_eq!(doc.text(), "[font]\nsize = 12\nfamily = \"X\"");
    }

    #[test]
    fn crlf_files_stay_crlf() {
        let mut doc = IniDoc::parse("[font]\r\nsize = 12\r\n");
        doc.set("font", "size", "13");
        doc.set("font", "family", "\"X\"");
        doc.set("cursor", "blink", "false");
        assert_eq!(
            doc.text(),
            "[font]\r\nsize = 13\r\nfamily = \"X\"\r\n\r\n[cursor]\r\nblink = false\r\n"
        );
    }

    #[test]
    fn duplicate_keys_edit_the_last_one_which_is_the_one_that_wins() {
        let mut doc = IniDoc::parse("[font]\nsize = 10\nsize = 11\n");
        assert_eq!(doc.get("font", "size").as_deref(), Some("11"));
        doc.set("font", "size", "13");
        assert_eq!(doc.text(), "[font]\nsize = 10\nsize = 13\n");
        assert_eq!(doc.unset("font", "size"), 2);
        assert_eq!(doc.text(), "[font]\n");
    }

    #[test]
    fn a_repeated_section_header_is_handled_across_blocks() {
        let mut doc =
            IniDoc::parse("[font]\nsize = 10\n[cursor]\nblink = true\n[font]\nfamily = \"A\"\n");
        assert_eq!(doc.get("font", "size").as_deref(), Some("10"));
        doc.set("font", "fallback", "\"B\"");
        assert_eq!(
            doc.text(),
            "[font]\nsize = 10\n[cursor]\nblink = true\n[font]\nfamily = \"A\"\nfallback = \"B\"\n"
        );
    }

    #[test]
    fn keys_before_any_section_belong_to_no_section() {
        let mut doc = IniDoc::parse("size = 99\n[font]\nfamily = \"A\"\n");
        assert_eq!(doc.get("font", "size"), None);
        doc.set("font", "size", "12");
        assert_eq!(doc.text(), "size = 99\n[font]\nfamily = \"A\"\nsize = 12\n");
    }

    #[test]
    fn unset_removes_only_the_assignment_lines() {
        let mut doc = IniDoc::parse(SAMPLE);
        assert_eq!(doc.unset("font", "size"), 1);
        assert_eq!(doc.unset("font", "size"), 0);
        assert_eq!(doc.text(), SAMPLE.replace("size = 12\n", ""));
    }

    #[test]
    fn unknown_keys_and_sections_are_preserved() {
        let text = "[weird]\nthing = 1\n[font]\nmystery = \"x\"\nsize = 12\n";
        let mut doc = IniDoc::parse(text);
        doc.set("font", "size", "20");
        assert_eq!(doc.text(), text.replace("size = 12", "size = 20"));
    }

    #[test]
    fn values_with_semicolons_comments_and_missing_values() {
        let mut doc = IniDoc::parse("[a]\nk=1;note\nj =\nq = \"a;b\" # c\n");
        assert_eq!(doc.get("a", "k").as_deref(), Some("1"));
        assert_eq!(doc.get("a", "q").as_deref(), Some("\"a;b\""));
        doc.set("a", "k", "2");
        doc.set("a", "j", "3");
        doc.set("a", "q", "\"z\"");
        assert_eq!(doc.text(), "[a]\nk=2;note\nj = 3\nq = \"z\" # c\n");
    }

    #[test]
    fn entries_report_line_numbers_and_unquote_values() {
        let doc = IniDoc::parse("[a]\nk = \"x\\\"y\\\\\"\n");
        let entries = doc.entries("a");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].line, 1);
        assert_eq!(entries[0].plain(), "x\"y\\");
    }

    #[test]
    fn sections_lists_each_name_once_in_order() {
        let doc = IniDoc::parse("[b]\n[a]\n[b]\n[ themes.x ]\n");
        assert_eq!(doc.sections(), ["b", "a", "themes.x"]);
        assert!(doc.has_section("a"));
        assert!(!doc.has_section("c"));
    }

    #[test]
    fn remove_line_drops_one_line() {
        let mut doc = IniDoc::parse("[a]\nk = 1\nj = 2\n");
        let line = doc.entries("a")[0].line;
        doc.remove_line(line);
        assert_eq!(doc.text(), "[a]\nj = 2\n");
    }
}
