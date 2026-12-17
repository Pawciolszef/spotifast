//! Lyrics in TTML, the way Apple Music, the AMLL TTML database and the lyric
//! editors around it write them: a `<p>` for each line, a `<span>` with
//! `begin` and `end` for each word or syllable, and the background vocals
//! in a `<span ttm:role="x-bg">` of their own. A space between two words is
//! the text between their spans; syllables of one word touch.
//!
//! Translations and romanisations (`x-translation`, `x-roman`) are left
//! out: the panel shows the words that are sung. Lines timed only as a
//! whole, and documents with no timing at all, read too.

use roxmltree::{Document, Node, ParsingOptions};

use super::{Line, Lyrics, Word};

/// More than any song's lyrics. A larger document is refused before it is
/// parsed, so a hostile file cannot make the parser hold more.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
/// Elements, texts and attributes together; a long song with every
/// syllable timed is a few thousand.
const MAX_NODES: u32 = 200_000;

/// The lyrics in a TTML document, or `None` when it holds no words.
pub fn parse(text: &str) -> Option<Lyrics> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.len() > MAX_BYTES {
        return None;
    }
    let options = ParsingOptions {
        // No DTD: TTML has no use for one, and refusing it keeps entity
        // expansion out of the picture.
        allow_dtd: false,
        nodes_limit: MAX_NODES,
    };
    let document = Document::parse_with_options(text, options).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "tt" {
        return None;
    }
    let untimed = attribute(root, "timing") == Some("None");
    let body = root
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "body")?;
    let mut lines: Vec<Line> = body
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "p")
        .filter_map(line)
        .collect();
    if lines.is_empty() {
        return None;
    }
    let synced = !untimed && lines.iter().all(|line| line.at_ms.is_some());
    if synced {
        lines.sort_by_key(|line| line.at_ms);
    } else {
        for line in &mut lines {
            line.at_ms = None;
            line.words.clear();
            line.background.clear();
        }
    }
    Some(Lyrics {
        lines,
        synced,
        instrumental: false,
    })
}

/// One `<p>`: its timed words when it has them, its text otherwise.
fn line(p: Node) -> Option<Line> {
    let begin = attribute(p, "begin").and_then(clock);
    let mut words = Vec::new();
    let mut background = Vec::new();
    let mut timed = false;
    gather(p, false, &mut words, &mut background, &mut timed);
    if timed {
        for words in [&mut words, &mut background] {
            fold_untimed_head(words);
            trim_end(words);
        }
        return Line::from_words(begin, words, background);
    }
    // A line timed as a whole: every piece of it is one text.
    let text: String = words
        .iter()
        .map(|word| word.text.as_str())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then(|| Line {
        at_ms: begin,
        text,
        ..Line::default()
    })
}

/// Walks `node`'s children into `words`, or into `background` inside an
/// `x-bg` span. Untimed text joins the word before it.
fn gather(
    node: Node,
    in_background: bool,
    words: &mut Vec<Word>,
    background: &mut Vec<Word>,
    timed: &mut bool,
) {
    for child in node.children() {
        let target = if in_background {
            &mut *background
        } else {
            &mut *words
        };
        if child.is_text() {
            push_text(target, child.text().unwrap_or_default());
            continue;
        }
        if !child.is_element() {
            continue;
        }
        match child.tag_name().name() {
            "br" => push_text(target, " "),
            "span" => match attribute(child, "role") {
                Some("x-bg") => gather(child, true, words, background, timed),
                // Not sung: a translation or a reading of the line.
                Some(role) if role.starts_with("x-") => {}
                _ => {
                    let has_spans = child
                        .children()
                        .any(|node| node.is_element() && node.tag_name().name() == "span");
                    let start = attribute(child, "begin").and_then(clock);
                    let end = attribute(child, "end").and_then(clock);
                    match (start, end, has_spans) {
                        (Some(start_ms), Some(end_ms), false) => {
                            *timed = true;
                            let text = collapse(&text_of(child));
                            if !text.is_empty() {
                                target.push(Word {
                                    start_ms,
                                    end_ms: end_ms.max(start_ms),
                                    text,
                                });
                            }
                        }
                        _ => gather(child, in_background, words, background, timed),
                    }
                }
            },
            _ => {}
        }
    }
}

/// Text that is not inside a timed span: a space between words joins the
/// word before it, other text the same word.
fn push_text(target: &mut Vec<Word>, text: &str) {
    let text = collapse(text);
    if text.is_empty() {
        return;
    }
    match target.last_mut() {
        Some(last) => {
            if !(text == " " && last.text.ends_with(' ')) {
                last.text.push_str(&text);
            }
        }
        // Before the first word a space means nothing; words still count,
        // as the text of a line that is timed as a whole.
        None if text == " " => {}
        None => target.push(Word {
            text,
            ..Word::default()
        }),
    }
}

/// Every run of whitespace as one space, as XML presents it.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if space {
        out.push(' ');
    }
    out
}

/// Text ahead of the first timed word has no time of its own; it is sung
/// with that word.
fn fold_untimed_head(words: &mut Vec<Word>) {
    if words.len() > 1 && words[0].start_ms == 0 && words[0].end_ms == 0 {
        let head = words.remove(0);
        words[0].text.insert_str(0, head.text.trim_start());
    }
}

/// The last word of a line keeps no trailing space.
fn trim_end(words: &mut [Word]) {
    if let Some(last) = words.last_mut() {
        let kept = last.text.trim_end().len();
        last.text.truncate(kept);
    }
}

fn text_of(node: Node) -> String {
    node.descendants()
        .filter(|node| node.is_text())
        .filter_map(|node| node.text())
        .collect()
}

/// An attribute by its local name, whatever namespace the writer put it in.
fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value())
}

/// A TTML time: `hh:mm:ss.fff`, `mm:ss.fff`, `ss.fff`, or seconds or
/// milliseconds with an `s` or `ms` after them.
fn clock(text: &str) -> Option<u32> {
    let text = text.trim();
    if let Some(millis) = text.strip_suffix("ms") {
        return decimal(millis, 0);
    }
    let text = text.strip_suffix('s').unwrap_or(text);
    let mut parts = text.rsplit(':');
    let seconds = decimal(parts.next()?, 3)?;
    let minutes = parts.next().map_or(Some(0), whole)?;
    let hours = parts.next().map_or(Some(0), whole)?;
    if parts.next().is_some() {
        return None;
    }
    hours
        .checked_mul(3_600_000)?
        .checked_add(minutes.checked_mul(60_000)?)?
        .checked_add(seconds)
}

fn whole(text: &str) -> Option<u32> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// `12.345` as a whole number of thousandths when `places` is 3, or as
/// itself, its fraction dropped, when `places` is 0.
fn decimal(text: &str, places: u32) -> Option<u32> {
    let (units, fraction) = text.split_once('.').unwrap_or((text, ""));
    let units = whole(units)?;
    if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut digits: String = fraction.chars().take(places as usize).collect();
    while digits.len() < places as usize {
        digits.push('0');
    }
    let fraction: u32 = if digits.is_empty() {
        0
    } else {
        digits.parse().ok()?
    };
    units.checked_mul(10u32.pow(places))?.checked_add(fraction)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape the AMLL database writes: one line of XML, the body's
    /// `div` in no namespace, syllables touching and spaces between words.
    const WORD_TIMED: &str = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" itunes:timing="Word"><head><metadata xmlns=""><ttm:agent type="person" xml:id="v1"/></metadata></head><body dur="01:00.000"><div xmlns="" begin="00:01.000" end="00:20.000"><p begin="00:01.000" end="00:04.000" ttm:agent="v1"><span begin="00:01.000" end="00:01.400">Hel</span><span begin="00:01.400" end="00:02.000">lo</span> <span begin="00:02.000" end="00:04.000">world</span><span ttm:role="x-translation" xml:lang="pl">Witaj świecie</span></p><p begin="29.230" end="32.260"><span begin="29.230" end="29.550">Lea</span><span begin="29.550" end="29.870">ve it</span> <span begin="29.870" end="31.400">all</span> <span ttm:role="x-bg"><span begin="31.100" end="31.380">(All</span> <span begin="31.380" end="32.260">gone)</span></span></p></div></body></tt>"#;

    #[test]
    fn words_and_syllables_keep_their_times_and_spaces() {
        let lyrics = parse(WORD_TIMED).unwrap();
        assert!(lyrics.synced && lyrics.has_words());
        let first = &lyrics.lines[0];
        assert_eq!(first.at_ms, Some(1_000));
        assert_eq!(first.text, "Hello world", "no translation in the sung line");
        let words: Vec<_> = first
            .words
            .iter()
            .map(|word| (word.start_ms, word.text.as_str()))
            .collect();
        assert_eq!(words, [(1_000, "Hel"), (1_400, "lo "), (2_000, "world")]);
    }

    #[test]
    fn background_vocals_are_their_own_words() {
        let lyrics = parse(WORD_TIMED).unwrap();
        let second = &lyrics.lines[1];
        assert_eq!(second.at_ms, Some(29_230), "seconds without minutes");
        assert_eq!(second.text, "Leave it all");
        let background: Vec<_> = second
            .background
            .iter()
            .map(|word| (word.start_ms, word.text.as_str()))
            .collect();
        assert_eq!(background, [(31_100, "(All "), (31_380, "gone)")]);
    }

    #[test]
    fn lines_timed_as_a_whole_and_untimed_documents_read() {
        let lines = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1.5s" end="3s">First   line</p><p begin="00:00:04.250" end="00:00:05">Second</p></div></body></tt>"#;
        let lyrics = parse(lines).unwrap();
        assert!(lyrics.synced && !lyrics.has_words());
        assert_eq!(lyrics.lines[0].text, "First line");
        assert_eq!(lyrics.lines[1].at_ms, Some(4_250));

        let untimed = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" itunes:timing="None"><body><div><p>Just words</p></div></body></tt>"#;
        let lyrics = parse(untimed).unwrap();
        assert!(!lyrics.synced);
        assert_eq!(lyrics.lines[0].at_ms, None);
    }

    #[test]
    fn hostile_or_foreign_documents_are_refused() {
        let laughs = r#"<?xml version="1.0"?><!DOCTYPE tt [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;">]><tt><body><div><p begin="1s">&b;</p></div></body></tt>"#;
        assert_eq!(parse(laughs), None, "no DTD, so no entities");
        assert_eq!(parse("<html><body><p>Hi</p></body></html>"), None);
        assert_eq!(parse("not xml"), None);
        assert_eq!(parse(&"x".repeat(MAX_BYTES + 1)), None);
    }

    #[test]
    fn clocks_read_every_ttml_shape_and_refuse_overflow() {
        assert_eq!(clock("00:38.108"), Some(38_108));
        assert_eq!(clock("1:02:03.5"), Some(3_723_500));
        assert_eq!(clock("29.23"), Some(29_230));
        assert_eq!(clock("12s"), Some(12_000));
        assert_eq!(clock("1500ms"), Some(1_500));
        assert_eq!(clock("99999999:00:00"), None);
        assert_eq!(clock("a:b"), None);
        assert_eq!(clock(""), None);
    }
}
