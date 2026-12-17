//! The word timings in an LRCLIB Lyricsfile.
//!
//! LRCLIB gives every record a `lyricsfile`, a YAML document whose `lines`
//! carry `text`, `start_ms` and `end_ms`, and, when the record is timed word
//! by word, `words` with each word's `text` and `start_ms`. This reads that
//! shape and nothing else of YAML: anything it does not expect, a block or a
//! multi-line scalar, an anchor, a tab, gives `None`, and the record's LRC
//! is used instead. Reading only the part we need keeps a YAML library out
//! of the build.

use super::{Line, Word};

/// Larger than any song's lyrics; LRCLIB's own documents are a few dozen
/// kilobytes.
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct DraftWord {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
}

#[derive(Default)]
struct DraftLine {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
    words: Vec<DraftWord>,
}

/// The timed lines of a Lyricsfile, or `None` when it is not one this can
/// read whole.
pub fn parse(text: &str) -> Option<Vec<Line>> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let mut rows = text.lines();
    // Everything before `lines:` is metadata and the plain text.
    rows.find(|row| row.trim_end() == "lines:")?;
    let mut lines: Vec<DraftLine> = Vec::new();
    let mut line_dash: Option<usize> = None;
    let mut word_dash: Option<usize> = None;
    let mut in_words = false;
    // A key this does not know, with a nested value: skip what is deeper.
    let mut skip_deeper: Option<usize> = None;
    for row in rows {
        let row = row.trim_end();
        if row.trim_start().is_empty() || row.trim_start().starts_with('#') {
            continue;
        }
        let indent = row.len() - row.trim_start_matches(' ').len();
        let content = &row[indent..];
        if content.starts_with('\t') {
            return None;
        }
        let (dash, content) = match content.strip_prefix("- ") {
            Some(rest) => (true, rest),
            None if content == "-" => return None,
            None => (false, content),
        };
        let field_indent = if dash { indent + 2 } else { indent };
        if indent == 0 && !dash {
            // The next top-level key: the lines are over.
            break;
        }
        if let Some(depth) = skip_deeper {
            if field_indent > depth {
                continue;
            }
            skip_deeper = None;
        }
        // The lines are a list: the first row under `lines:` opens an item.
        if line_dash.is_none() && !dash {
            return None;
        }
        let first = *line_dash.get_or_insert(indent);
        if dash && indent == first {
            lines.push(DraftLine::default());
            in_words = false;
            word_dash = None;
        } else if dash && in_words && indent > first && word_dash.is_none_or(|at| at == indent) {
            word_dash = Some(indent);
            lines.last_mut()?.words.push(DraftWord::default());
        } else if dash {
            return None;
        }
        let (key, value) = key_value(content)?;
        let line = lines.last_mut()?;
        let is_word_field = in_words && word_dash.is_some_and(|at| field_indent == at + 2);
        if is_word_field {
            let word = line.words.last_mut()?;
            match key {
                "text" => word.text = scalar(value)?,
                "start_ms" => word.start_ms = Some(number(value)?),
                "end_ms" => word.end_ms = Some(number(value)?),
                _ if value.is_empty() => skip_deeper = Some(field_indent),
                _ => {}
            }
        } else if field_indent == first + 2 {
            in_words = false;
            match key {
                "text" => line.text = scalar(value)?,
                "start_ms" => line.start_ms = Some(number(value)?),
                "end_ms" => line.end_ms = Some(number(value)?),
                "words" if value.is_empty() => {
                    in_words = true;
                    word_dash = None;
                }
                "words" if value == "[]" => {}
                "words" => return None,
                _ if value.is_empty() => skip_deeper = Some(field_indent),
                _ => {}
            }
        } else {
            return None;
        }
    }
    let lines: Option<Vec<Line>> = lines.into_iter().map(finish).collect();
    lines.filter(|lines| !lines.is_empty())
}

/// A drafted line as a lyrics line; `None` when it has no start.
fn finish(draft: DraftLine) -> Option<Line> {
    let start_ms = draft.start_ms?;
    let line_end = draft.end_ms.unwrap_or(start_ms).max(start_ms);
    let starts: Vec<u32> = draft
        .words
        .iter()
        .map(|word| word.start_ms)
        .collect::<Option<_>>()?;
    let words: Vec<Word> = draft
        .words
        .into_iter()
        .enumerate()
        .map(|(at, word)| {
            let start_ms = starts[at];
            // A word ends where the next begins, the last with the line.
            let end_ms = word
                .end_ms
                .or_else(|| starts.get(at + 1).copied())
                .unwrap_or(line_end)
                .max(start_ms);
            Word {
                start_ms,
                end_ms,
                text: word.text,
            }
        })
        .filter(|word| !word.text.is_empty())
        .collect();
    if words.is_empty() {
        let text = draft.text.trim().to_string();
        return Some(Line {
            at_ms: Some(start_ms),
            text,
            ..Line::default()
        });
    }
    Line::from_words(Some(start_ms), words, Vec::new())
}

/// `key: value` or `key:`, for the plain lowercase keys a Lyricsfile uses.
fn key_value(content: &str) -> Option<(&str, &str)> {
    let (key, value) = match content.split_once(": ") {
        Some((key, value)) => (key, value.trim()),
        None => (content.strip_suffix(':')?, ""),
    };
    key.bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        .then_some((key, value))
}

fn number(value: &str) -> Option<u32> {
    let value = strip_comment(value);
    (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
}

/// A scalar written on one line: plain, `'single'` or `"double"` quoted.
fn scalar(value: &str) -> Option<String> {
    if let Some(inner) = value.strip_prefix('\'') {
        let inner = inner.strip_suffix('\'')?;
        // Inside single quotes a quote is written twice; one alone would
        // mean the scalar ended early and continues on another line.
        if inner.replace("''", "").contains('\'') {
            return None;
        }
        return Some(inner.replace("''", "'"));
    }
    if let Some(inner) = value.strip_prefix('"') {
        return double_quoted(inner);
    }
    match value.chars().next() {
        // Blocks, anchors, tags, flow collections, reserved indicators.
        Some('|' | '>' | '&' | '*' | '!' | '{' | '[' | '%' | '@' | '`') => None,
        _ => {
            let value = strip_comment(value);
            Some(match value {
                "~" | "null" | "Null" | "NULL" => String::new(),
                value => value.to_string(),
            })
        }
    }
}

/// A plain scalar without the ` # comment` after it.
fn strip_comment(value: &str) -> &str {
    value.find(" #").map_or(value, |at| &value[..at]).trim_end()
}

/// The rest of a `"double quoted"` scalar after its opening quote. It must
/// close on the same line.
fn double_quoted(inner: &str) -> Option<String> {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    loop {
        match chars.next()? {
            '"' => {
                let rest: String = chars.collect();
                let rest = rest.trim();
                return (rest.is_empty() || rest.starts_with('#')).then_some(out);
            }
            '\\' => {
                let escaped = match chars.next()? {
                    '0' => '\0',
                    'a' => '\u{7}',
                    'b' => '\u{8}',
                    't' | '\t' => '\t',
                    'n' => '\n',
                    'v' => '\u{b}',
                    'f' => '\u{c}',
                    'r' => '\r',
                    'e' => '\u{1b}',
                    ' ' => ' ',
                    '"' => '"',
                    '/' => '/',
                    '\\' => '\\',
                    'N' => '\u{85}',
                    '_' => '\u{a0}',
                    'L' => '\u{2028}',
                    'P' => '\u{2029}',
                    'x' => hex(&mut chars, 2)?,
                    'u' => hex(&mut chars, 4)?,
                    'U' => hex(&mut chars, 8)?,
                    _ => return None,
                };
                out.push(escaped);
            }
            c => out.push(c),
        }
    }
}

fn hex(chars: &mut std::str::Chars, digits: usize) -> Option<char> {
    let text: String = chars.by_ref().take(digits).collect();
    if text.len() != digits {
        return None;
    }
    char::from_u32(u32::from_str_radix(&text, 16).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape LRCLIB serves: metadata, the plain text as a block, then
    /// the timed lines with their words. Words carry no end of their own.
    const WORD_TIMED: &str = "version: '1.0'
metadata:
  title: A Song
  artist: Someone
  duration_ms: 144000
  instrumental: false
plain: |
  lines:
  - text: not a line, part of the plain block
  First line
lines:
- text: Same old 'song'
  start_ms: 1870
  end_ms: 2985
  words:
  - text: 'Same '
    start_ms: 1870
  - text: 'old '
    start_ms: 2152
  - text: \"'song'\"
    start_ms: 2401
- text: Don't stop
  start_ms: 3610
  end_ms: 4663
  words:
  - text: 'Don''t '
    start_ms: 3610
  - text: stop # the end
    start_ms: 3900
";

    #[test]
    fn words_keep_their_starts_and_end_where_the_next_begins() {
        let lines = parse(WORD_TIMED).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].at_ms, Some(1_870));
        assert_eq!(lines[0].text, "Same old 'song'");
        let words: Vec<_> = lines[0]
            .words
            .iter()
            .map(|word| (word.start_ms, word.end_ms, word.text.as_str()))
            .collect();
        assert_eq!(
            words,
            [
                (1_870, 2_152, "Same "),
                (2_152, 2_401, "old "),
                (2_401, 2_985, "'song'")
            ]
        );
        assert_eq!(lines[1].text, "Don't stop", "'' is one quote");
        assert_eq!(lines[1].words[1].text, "stop", "a comment is not text");
    }

    #[test]
    fn indented_word_lists_and_line_timed_records_read() {
        let indented = "lines:\n  - text: Hi there\n    start_ms: 10\n    end_ms: 900\n    words:\n      - text: 'Hi '\n        start_ms: 10\n      - text: there\n        start_ms: 400\n";
        let lines = parse(indented).unwrap();
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(
            lines[0].words[1].end_ms, 900,
            "the last word ends with the line"
        );

        let by_line = "lines:\n- text: Only lines\n  start_ms: 500\n  end_ms: 900\n  words: []\n";
        let lines = parse(by_line).unwrap();
        assert!(lines[0].words.is_empty());
        assert_eq!(lines[0].text, "Only lines");
    }

    #[test]
    fn unknown_keys_are_skipped_with_what_they_hold() {
        let text = "lines:\n- text: Hi\n  start_ms: 10\n  agent:\n    name: lead\n    side: left\n  words:\n  - text: Hi\n    start_ms: 10\n    style: x\n";
        let lines = parse(text).unwrap();
        assert_eq!(lines[0].words.len(), 1);
    }

    #[test]
    fn yaml_this_cannot_read_whole_is_refused() {
        for text in [
            "lines:\n- text: |\n    a block\n  start_ms: 1\n",
            "lines:\n- text: 'not closed\n    here'\n  start_ms: 1\n",
            "lines:\n- text: &anchor Hi\n  start_ms: 1\n",
            "lines:\n- text: \"bad \\q escape\"\n  start_ms: 1\n",
            "lines:\n- text: Hi\n  start_ms: soon\n",
            "lines:\n- text: Hi\n  start_ms: 1\n  words:\n  - text: Hi\n",
            "metadata:\n  title: no lines\n",
        ] {
            assert!(parse(text).is_none(), "{text}");
        }
    }

    #[test]
    fn double_quoted_escapes_read() {
        assert_eq!(
            double_quoted(r#"caf\u00e9 \"x\" \x41"  # comment"#).as_deref(),
            Some("café \"x\" A")
        );
        assert_eq!(double_quoted(r#"no end"#), None);
    }
}
