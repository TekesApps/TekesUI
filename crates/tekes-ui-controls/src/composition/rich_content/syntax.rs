//! Syntax scopes become shared semantic ink; parsing never changes the document.
use super::RichDocument;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::composition) struct CodeSpan {
    pub display: Range<usize>,
    pub token: &'static str,
}

#[cfg(feature = "syntax-highlighting")]
static SYNTAXES: std::sync::OnceLock<syntect::parsing::SyntaxSet> = std::sync::OnceLock::new();

/// Optionally pre-load the default syntax definitions on a background thread so
/// the first synchronous code-block parse does not pay cold deserialization on
/// the UI thread. Safe to call repeatedly; no-op without `syntax-highlighting`.
pub fn warm_syntax_highlighting() {
    #[cfg(feature = "syntax-highlighting")]
    {
        static WARM: std::sync::Once = std::sync::Once::new();
        WARM.call_once(|| {
            let _ = std::thread::Builder::new()
                .name("tekes-syntax-warm".into())
                .spawn(|| {
                    let _ =
                        SYNTAXES.get_or_init(syntect::parsing::SyntaxSet::load_defaults_newlines);
                });
        });
    }
}

#[cfg(feature = "syntax-highlighting")]
pub(in crate::composition) fn parse_code_slice(
    language: &str,
    text: &str,
    display_start: usize,
) -> Result<Vec<CodeSpan>, String> {
    use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};

    if language.is_empty() {
        return Ok(Vec::new());
    }
    let syntaxes = SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines);
    let Some(syntax) = syntaxes.find_syntax_by_token(language) else {
        return Ok(Vec::new()); // Unknown language is explicitly plain text.
    };
    let mut spans = Vec::new();
    let mut parser = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut offset = display_start;
    for line in text.split_inclusive('\n') {
        let operations = parser
            .parse_line(line, syntaxes)
            .map_err(|error| format!("{language} code at UTF-16 {offset}: {error}"))?;
        let mut previous = 0;
        for (position, operation) in operations {
            append(&mut spans, &stack, &line[previous..position], &mut offset);
            stack
                .apply(&operation)
                .map_err(|error| format!("{language} scope at UTF-16 {offset}: {error}"))?;
            previous = position;
        }
        append(&mut spans, &stack, &line[previous..], &mut offset);
    }
    Ok(spans)
}

#[cfg(not(feature = "syntax-highlighting"))]
pub(in crate::composition) fn parse_code_slice(
    _language: &str,
    _text: &str,
    _display_start: usize,
) -> Result<Vec<CodeSpan>, String> {
    Ok(Vec::new())
}

#[cfg(feature = "syntax-highlighting")]
pub(super) fn parse(document: &RichDocument) -> Result<Vec<CodeSpan>, String> {
    use super::RichBlockKind;

    let mut spans = Vec::new();
    let mut units: Option<Vec<u16>> = None;
    for block in document
        .blocks()
        .iter()
        .filter(|block| block.kind() == RichBlockKind::Code)
    {
        let Some(language) = block.language().filter(|language| !language.is_empty()) else {
            continue;
        };
        let units = units.get_or_insert_with(|| document.text().encode_utf16().collect());
        let text = String::from_utf16(&units[block.display()]).expect("validated block boundaries");
        spans.extend(parse_code_slice(language, &text, block.display().start)?);
    }
    Ok(spans)
}

#[cfg(not(feature = "syntax-highlighting"))]
pub(super) fn parse(document: &RichDocument) -> Result<Vec<CodeSpan>, String> {
    let _ = document;
    Ok(Vec::new())
}

#[cfg(feature = "syntax-highlighting")]
struct TokenScopes {
    json_constant: syntect::parsing::Scope,
    json_key: syntect::parsing::Scope,
    json: syntect::parsing::Scope,
    comment: syntect::parsing::Scope,
    string: syntect::parsing::Scope,
    number: syntect::parsing::Scope,
    functions: [syntect::parsing::Scope; 2],
    types: [syntect::parsing::Scope; 7],
    keywords: [syntect::parsing::Scope; 3],
}

#[cfg(feature = "syntax-highlighting")]
fn token_scopes() -> &'static TokenScopes {
    static SCOPES: std::sync::OnceLock<TokenScopes> = std::sync::OnceLock::new();
    SCOPES.get_or_init(|| {
        let s = |name| syntect::parsing::Scope::new(name).expect("valid static scope");
        TokenScopes {
            json: s("source.json"),
            json_key: s("meta.structure.dictionary.key.json"),
            json_constant: s("constant.language.json"),
            comment: s("comment"),
            string: s("string"),
            number: s("constant.numeric"),
            functions: [s("entity.name.function"), s("support.function")],
            types: [
                s("entity.name.type"),
                s("entity.name.struct"),
                s("entity.name.enum"),
                s("entity.name.trait"),
                s("entity.name.class"),
                s("support.type"),
                s("support.class"),
            ],
            keywords: [s("keyword"), s("storage.type"), s("storage.modifier")],
        }
    })
}

#[cfg(feature = "syntax-highlighting")]
fn append(
    spans: &mut Vec<CodeSpan>,
    stack: &syntect::parsing::ScopeStack,
    text: &str,
    offset: &mut usize,
) {
    let start = *offset;
    *offset += text.encode_utf16().count();
    if text.is_empty() {
        return;
    }
    // Outer comments/strings own embedded punctuation and escape sequences.
    let ts = token_scopes();
    let has = |prefix: syntect::parsing::Scope| {
        stack.scopes.iter().any(|&scope| prefix.is_prefix_of(scope))
    };
    let json = stack.scopes.first() == Some(&ts.json);
    let token = if has(ts.comment) {
        "c-code-comment"
    } else if json && has(ts.json_key) {
        // Syntect also assigns string.quoted.double.json to the entire key.
        "c-code-keyword"
    } else if has(ts.string) {
        "c-code-string"
    } else if has(ts.number) || (json && has(ts.json_constant)) {
        "c-code-number"
    } else if ts.functions.iter().copied().any(has) {
        "c-code-function"
    } else if ts.types.iter().copied().any(has) {
        "c-code-type"
    } else if ts.keywords.iter().copied().any(has) {
        "c-code-keyword"
    } else {
        return;
    };
    if let Some(last) = spans
        .last_mut()
        .filter(|last| last.token == token && last.display.end == start)
    {
        last.display.end = *offset;
    } else {
        spans.push(CodeSpan {
            display: start..*offset,
            token,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "syntax-highlighting")]
    #[test]
    fn rust_scopes_preserve_unicode_offsets_and_multiline_comment_state() {
        let source = "```rust\nlet title = \"你好🦀\"; /* start\n42 still comment */ let n = 12;\nstruct Sample;\nfn render() {}\n```";
        let document = RichDocument::from_markdown(source);
        let units: Vec<_> = document.text().encode_utf16().collect();
        let spans = parse(&document).unwrap();
        let texts = |token| {
            spans
                .iter()
                .filter(|span| span.token == token)
                .map(|span| String::from_utf16(&units[span.display.clone()]).unwrap())
                .collect::<Vec<_>>()
                .join("")
        };
        assert!(texts("c-code-keyword").contains("let"));
        assert!(texts("c-code-type").contains("Sample"));
        assert!(texts("c-code-function").contains("render"));
        assert!(texts("c-code-string").contains("你好🦀"));
        assert!(texts("c-code-number").contains("12"));
        assert!(!texts("c-code-number").contains("42"));
        assert!(texts("c-code-comment").contains("42 still comment"));
        assert_eq!(document.source(), source);
        for span in spans {
            assert!(document.display_to_source(span.display).is_some());
        }
    }

    #[cfg(feature = "syntax-highlighting")]
    #[test]
    fn json_keys_and_literals_preserve_escaped_and_nested_utf16_ranges() {
        let source = r#"{
  "项目🦀": [{"a\"b": "值🧭: true, \"x\" \\ \u0041", "n": -12.5e+3}],
  "flags": [true, false, null, "null", 0]
}"#;
        let start = "前缀🧪".encode_utf16().count();
        let spans = parse_code_slice("json", source, start).unwrap();
        let expected = [
            ("c-code-keyword", r#""项目🦀""#),
            ("c-code-keyword", r#""a\"b""#),
            ("c-code-string", r#""值🧭: true, \"x\" \\ \u0041""#),
            ("c-code-keyword", r#""n""#),
            ("c-code-number", "-12.5e+3"),
            ("c-code-keyword", r#""flags""#),
            ("c-code-number", "true"),
            ("c-code-number", "false"),
            ("c-code-number", "null"),
            ("c-code-string", r#""null""#),
            ("c-code-number", "0"),
        ];
        assert_eq!(spans.len(), expected.len(), "{spans:?}");
        let mut cursor = 0;
        for (span, (token, text)) in spans.iter().zip(expected) {
            let byte = cursor + source[cursor..].find(text).unwrap();
            let from = start + source[..byte].encode_utf16().count();
            assert_eq!(span.token, token, "{text}");
            assert_eq!(
                span.display,
                from..from + text.encode_utf16().count(),
                "{text}"
            );
            cursor = byte + text.len();
        }
    }

    #[cfg(feature = "syntax-highlighting")]
    #[test]
    fn unknown_or_omitted_languages_are_plain_and_each_fence_resets_parser_state() {
        for language in ["", "not-a-real-language"] {
            let document = RichDocument::from_markdown(&format!("```{language}\nlet n = 12;\n```"));
            assert!(parse(&document).unwrap().is_empty());
        }
        let document =
            RichDocument::from_markdown("```rust\n/* unfinished\n```\n\n```rust\nlet n = 12;\n```");
        let second = document.blocks()[1].display();
        assert!(
            parse(&document)
                .unwrap()
                .iter()
                .any(|span| span.token == "c-code-number" && second.contains(&span.display.start))
        );
    }

    #[cfg(feature = "syntax-highlighting")]
    #[test]
    fn warm_syntax_highlighting_is_idempotent_and_preserves_classification() {
        warm_syntax_highlighting();
        warm_syntax_highlighting();
        let src = "// note\nlet s = \"abc\"; let n = 42; struct Foo; fn bar() {}\n";
        let spans = parse_code_slice("rust", src, 0).unwrap();
        let tokens: std::collections::HashSet<&str> = spans.iter().map(|s| s.token).collect();
        for expected in [
            "c-code-comment",
            "c-code-string",
            "c-code-number",
            "c-code-function",
            "c-code-type",
            "c-code-keyword",
        ] {
            assert!(tokens.contains(expected), "missing token {expected}");
        }
        let plain = RichDocument::from_markdown("普通段落没有任何代码块🦀\n\n- 列表");
        assert!(parse(&plain).unwrap().is_empty());
    }

    #[cfg(not(feature = "syntax-highlighting"))]
    #[test]
    fn plain_text_fallback_emits_no_syntax_spans_when_feature_disabled() {
        assert!(
            parse_code_slice("json", r#"{"ok": true}"#, 4)
                .unwrap()
                .is_empty()
        );
        let source = "```rust\nlet n = 12;\n```";
        let document = RichDocument::from_markdown(source);
        assert!(parse(&document).unwrap().is_empty());
        assert_eq!(document.source(), source);
    }
}
