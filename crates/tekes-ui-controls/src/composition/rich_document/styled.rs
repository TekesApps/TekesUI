//! Additional block projections for the opt-in reader. All ranges entering the
//! common document builder still refer to bytes in the original Markdown.
use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::composition) enum Decoration {
    #[default]
    Plain,
    Quote,
    Rule,
    List {
        depth: usize,
        marker_bytes: usize,
    },
    Header,
    Table {
        header: bool,
        columns: usize,
    },
    Image(String),
}

fn projected(
    range: Range<usize>,
    fragments: Vec<Fragment>,
    decoration: Decoration,
) -> PendingBlock {
    PendingBlock {
        fragments,
        source_bytes: range,
        role: TextRole::UiBody,
        kind: RichBlockKind::Paragraph,
        language: None,
        legacy: None,
        decoration,
    }
}

pub(super) fn header(raw: &str, base: usize, language: &str) -> PendingBlock {
    let start = base + raw.find(language).expect("fence language");
    let range = start..start + language.len();
    projected(
        range.clone(),
        vec![Fragment {
            text: language.to_owned(),
            source_bytes: range,
        }],
        Decoration::Header,
    )
}

fn cells(line: &str) -> Option<Vec<Range<usize>>> {
    let base = line.len() - line.trim_start().len() + 1;
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    let mut result = Vec::new();
    let trim = |start: usize, end: usize| {
        let cell = &inner[start..end];
        let offset = base + start + cell.len() - cell.trim_start().len();
        offset..offset + cell.trim().len()
    };
    let mut start = 0;
    let mut cursor = 0;
    while cursor < inner.len() {
        match inner.as_bytes()[cursor] {
            b'`' => {
                if let Ok((_, _, end)) = find_backtick_span(inner, cursor) {
                    cursor = end;
                    continue;
                }
            }
            b'|' if !inner[..cursor].ends_with('\\') => {
                result.push(trim(start, cursor));
                start = cursor + 1;
            }
            _ => {}
        }
        cursor += inner[cursor..].chars().next()?.len_utf8();
    }
    result.push(trim(start, inner.len()));
    Some(result)
}

fn table_row(raw: &str, base: usize, parts: &[Range<usize>], header: bool) -> PendingBlock {
    let mut fragments = Vec::new();
    let mut end = base;
    for (i, cell) in parts.iter().enumerate() {
        let start = base + cell.start;
        if i > 0 {
            fragments.push(Fragment {
                text: "\t".into(),
                source_bytes: end..start,
            });
        }
        end = start + cell.len();
        fragments.push(Fragment {
            text: raw[cell.clone()].replace('\t', " "),
            source_bytes: start..end,
        });
    }
    projected(
        base..base + raw.len(),
        fragments,
        Decoration::Table {
            header,
            columns: parts.len(),
        },
    )
}

pub(super) fn parse_special(
    source: &str,
    line: &SourceLine,
    lines: &mut std::iter::Peekable<std::vec::IntoIter<SourceLine>>,
    out: &mut Vec<PendingBlock>,
    paragraph: &mut SourceLines,
) -> bool {
    let raw = &source[line.content.clone()];
    let text = raw.trim();
    let start = line.content.start + raw.len() - raw.trim_start().len();
    let range = start..start + text.len();
    let literal = |body: &str| Fragment {
        text: body.to_owned(),
        source_bytes: range.end - body.len()..range.end,
    };
    if let Some(parts) = cells(raw)
        && let Some(separator_line) = lines.peek().map(|next| &source[next.content.clone()])
        && let Some(separator) = cells(separator_line)
        && separator.len() == parts.len()
        && separator.iter().all(|cell| {
            let dashes = separator_line[cell.clone()].trim_matches(':');
            dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
        })
    {
        flush_paragraph(source, out, paragraph);
        lines.next();
        out.push(table_row(raw, line.content.start, &parts, true));
        while let Some(next) = lines.peek() {
            let row = &source[next.content.clone()];
            let Some(values) = cells(row).filter(|values| values.len() == parts.len()) else {
                break;
            };
            out.push(table_row(row, next.content.start, &values, false));
            lines.next();
        }
        return true;
    }
    let first = text.as_bytes()[0];
    let block = if matches!(first, b'-' | b'*' | b'_')
        && text.bytes().all(|b| b == first || b.is_ascii_whitespace())
        && text.bytes().filter(|&b| b == first).count() >= 3
    {
        projected(
            range.clone(),
            vec![Fragment {
                text: "\u{200b}".into(),
                source_bytes: range.clone(),
            }],
            Decoration::Rule,
        )
    } else if let Some(body) = text.strip_prefix('>') {
        let mut block = projected(
            range.clone(),
            vec![literal(body.trim_start())],
            Decoration::Quote,
        );
        while let Some(next) = lines.peek() {
            let next_text = source[next.content.clone()].trim_end();
            let Some(body) = next_text.trim_start().strip_prefix('>') else {
                break;
            };
            let body = body.trim_start();
            let end = next.content.start + next_text.len();
            block.fragments.push(Fragment {
                text: "\n".into(),
                source_bytes: block.source_bytes.end..end - body.len(),
            });
            block.fragments.push(Fragment {
                text: body.into(),
                source_bytes: end - body.len()..end,
            });
            block.source_bytes.end = end;
            lines.next();
        }
        block
    } else if let Some(rest) = text.strip_prefix("![")
        && let Some((alt, key)) = rest.strip_suffix(')').and_then(|s| s.split_once("]("))
        && !key.is_empty()
        && !key.contains(')')
        && !alt.contains(']')
    {
        let frag = if alt.is_empty() {
            Fragment {
                text: "\u{fffc}".into(),
                source_bytes: range.clone(),
            }
        } else {
            Fragment {
                text: alt.into(),
                source_bytes: start + 2..start + 2 + alt.len(),
            }
        };
        projected(range.clone(), vec![frag], Decoration::Image(key.into()))
    } else {
        let Some((marker, body)) = text.split_once(' ') else {
            return false;
        };
        let shown = if matches!(marker, "-" | "*" | "+") {
            "•"
        } else if let Some(number) = marker.strip_suffix(['.', ')'])
            && !number.is_empty()
            && number.len() <= 9
            && number.bytes().all(|b| b.is_ascii_digit())
        {
            marker
        } else {
            return false;
        };
        let body = body.trim_start();
        let indent: usize = raw[..start - line.content.start]
            .chars()
            .map(|ch| if ch == '\t' { 4 } else { 1 })
            .sum();
        let mut block = projected(
            range.clone(),
            vec![
                Fragment {
                    text: format!("{shown} "),
                    source_bytes: start..range.end - body.len(),
                },
                literal(body),
            ],
            Decoration::List {
                depth: indent / 2,
                marker_bytes: shown.len(),
            },
        );
        block.kind = RichBlockKind::Bullet;
        block
    };
    flush_paragraph(source, out, paragraph);
    out.push(block);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styled_projection_keeps_unicode_source_links_and_literal_code_distinct() {
        let source = "> 中 `e\u{301}🦀 [fake](x)` [真](ok)\r\n> 二\r\n\r\n| 名 | 值 |\r\n| --- | --- |\r\n| `a|b` | [表](cell) |\r\n![描述](file:///unauthorized)\r\n```rs\r\n`raw`\r\n```";
        let doc = RichDocument::from_styled_markdown(source);
        assert_eq!(doc.source(), source);
        assert_eq!(
            doc.text(),
            "中 e\u{301}🦀 [fake](x) 真\n二\n名\t值\na|b\t表\n描述\nrs\n`raw`"
        );
        assert_eq!(
            doc.links().iter().map(RichLink::target).collect::<Vec<_>>(),
            ["ok", "cell"]
        );
        for needle in ["e\u{301}🦀", "a|b", "真", "表", "描述", "rs", "`raw`"] {
            let offset = doc.text().find(needle).unwrap();
            let start = byte_to_utf16(doc.text(), offset);
            let display = start..start + needle.encode_utf16().count();
            let mapped = doc.display_to_source(display.clone()).unwrap();
            let original = source.encode_utf16().collect::<Vec<_>>();
            assert_eq!(
                String::from_utf16(&original[mapped.clone()]).unwrap(),
                needle
            );
            assert_eq!(doc.source_to_display(mapped), Some(display));
        }
        assert!(doc.display_to_source(3..4).is_none());
        assert!(
            RichDocument::from_markdown("> `raw`")
                .text()
                .contains("> `raw`")
        );
    }

    #[test]
    fn malformed_markers_and_untrusted_image_targets_do_not_become_actions() {
        let doc = RichDocument::from_styled_markdown(
            "![private](https://example.invalid/x)\n\n| a | b |\n| -- | --- |\n\n`unfinished\n\n`x`\u{301}",
        );
        assert_eq!(
            doc.text(),
            "private\n| a | b | | -- | --- |\n`unfinished\n`x`\u{301}"
        );
        assert!(doc.links().is_empty());
    }
}
