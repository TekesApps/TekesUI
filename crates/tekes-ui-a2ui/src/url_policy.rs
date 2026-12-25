//! Dual-context "Block, Never Clean Up" URL security policy for A2UI v1.0.

/// Context under which a URL is validated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlContext {
    Media,
    Navigation,
}

/// Redacted diagnostic emitted whenever a URL is blocked.
///
/// Never includes raw credentials, query strings, fragments, or full sensitive paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlBlockedDiagnostic {
    pub code: &'static str,
    pub context: UrlContext,
    pub reason: &'static str,
    pub redacted_scheme: String,
}

impl UrlBlockedDiagnostic {
    fn new(context: UrlContext, reason: &'static str, raw: &str) -> Self {
        Self {
            code: "URL_BLOCKED",
            context,
            reason,
            redacted_scheme: extract_redacted_scheme(raw),
        }
    }
}

fn extract_redacted_scheme(raw: &str) -> String {
    let prefix: String = raw
        .chars()
        .take_while(|c| *c != ':' && *c != '/' && *c != '?' && *c != '#')
        .take(16)
        .collect();
    if raw.len() > prefix.len() && raw[prefix.len()..].starts_with(':') {
        let lower = prefix.to_ascii_lowercase();
        if lower
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return format!("{lower}:");
        }
        return "<invalid-scheme>".to_owned();
    }
    "<none>".to_owned()
}

fn is_unicode_format_or_control(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
        )
}

fn precheck_raw(raw: &str, context: UrlContext) -> Result<(), UrlBlockedDiagnostic> {
    if raw.is_empty() {
        return Err(UrlBlockedDiagnostic::new(context, "URL is empty", raw));
    }
    if raw.chars().any(char::is_whitespace) {
        return Err(UrlBlockedDiagnostic::new(
            context,
            "URL contains whitespace",
            raw,
        ));
    }
    if raw.chars().any(is_unicode_format_or_control) {
        return Err(UrlBlockedDiagnostic::new(
            context,
            "URL contains control or format character",
            raw,
        ));
    }
    if raw.contains('\\') {
        return Err(UrlBlockedDiagnostic::new(
            context,
            "URL contains backslash",
            raw,
        ));
    }
    Ok(())
}

fn split_scheme(raw: &str) -> Option<(&str, &str)> {
    let colon = raw.find(':')?;
    let scheme = &raw[..colon];
    let rest = &raw[colon + 1..];
    if scheme.is_empty() {
        return None;
    }
    let first = scheme.as_bytes()[0];
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !scheme
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    Some((scheme, rest))
}

fn validate_http_authority(
    rest: &str,
    context: UrlContext,
    raw: &str,
) -> Result<(), UrlBlockedDiagnostic> {
    let Some(after_slashes) = rest.strip_prefix("//") else {
        return Err(UrlBlockedDiagnostic::new(
            context,
            "http/https URL must start with '//'",
            raw,
        ));
    };
    let authority_end = after_slashes
        .find(['/', '?', '#'])
        .unwrap_or(after_slashes.len());
    let authority = &after_slashes[..authority_end];
    if authority.is_empty() {
        return Err(UrlBlockedDiagnostic::new(
            context,
            "http/https URL has empty host",
            raw,
        ));
    }
    if authority.contains('@') {
        return Err(UrlBlockedDiagnostic::new(
            context,
            "http/https URL must not contain userinfo",
            raw,
        ));
    }
    let host = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some(close) = after_bracket.find(']') else {
            return Err(UrlBlockedDiagnostic::new(
                context,
                "invalid IPv6 host literal",
                raw,
            ));
        };
        let inner = &after_bracket[..close];
        if inner.is_empty() {
            return Err(UrlBlockedDiagnostic::new(
                context,
                "empty IPv6 host literal",
                raw,
            ));
        }
        let trailing = &after_bracket[close + 1..];
        if !trailing.is_empty() {
            let Some(port) = trailing.strip_prefix(':') else {
                return Err(UrlBlockedDiagnostic::new(
                    context,
                    "invalid characters after IPv6 host",
                    raw,
                ));
            };
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return Err(UrlBlockedDiagnostic::new(context, "invalid port", raw));
            }
        }
        inner
    } else if let Some((h, port)) = authority.rsplit_once(':') {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(UrlBlockedDiagnostic::new(context, "invalid port", raw));
        }
        h
    } else {
        authority
    };
    if host.is_empty() {
        return Err(UrlBlockedDiagnostic::new(
            context,
            "http/https URL has empty host",
            raw,
        ));
    }
    Ok(())
}

/// Validate a media URL (`Image.url`, `Video.url`, `Video.posterUrl`, `AudioPlayer.url`).
///
/// Allowed:
/// - `http:` / `https:` with `//`, non-empty host, no userinfo
/// - `data:` with MIME type `image/*`, `audio/*`, or `video/*` (explicitly rejecting `image/svg+xml`)
/// - Same-origin relative paths (rejecting protocol-relative `//host` and hidden schemes)
pub fn validate_media_url(raw: &str) -> Result<(), UrlBlockedDiagnostic> {
    precheck_raw(raw, UrlContext::Media)?;
    if raw.starts_with("//") {
        return Err(UrlBlockedDiagnostic::new(
            UrlContext::Media,
            "protocol-relative URL is disallowed",
            raw,
        ));
    }
    if let Some((scheme, rest)) = split_scheme(raw) {
        let lower = scheme.to_ascii_lowercase();
        match lower.as_str() {
            "http" | "https" => return validate_http_authority(rest, UrlContext::Media, raw),
            "data" => {
                let Some((meta, _payload)) = rest.split_once(',') else {
                    return Err(UrlBlockedDiagnostic::new(
                        UrlContext::Media,
                        "malformed data URL",
                        raw,
                    ));
                };
                let mime = meta.split(';').next().unwrap_or("").to_ascii_lowercase();
                if mime == "image/svg+xml" {
                    return Err(UrlBlockedDiagnostic::new(
                        UrlContext::Media,
                        "image/svg+xml data URL is blocked",
                        raw,
                    ));
                }
                if let Some(("image" | "audio" | "video", subtype)) = mime.split_once('/')
                    && !subtype.is_empty()
                    && !subtype.contains('/')
                {
                    return Ok(());
                }
                return Err(UrlBlockedDiagnostic::new(
                    UrlContext::Media,
                    "disallowed data URL MIME type",
                    raw,
                ));
            }
            _ => {
                return Err(UrlBlockedDiagnostic::new(
                    UrlContext::Media,
                    "disallowed media URL scheme",
                    raw,
                ));
            }
        }
    }
    // Check for disguised scheme before first slash/query/fragment.
    let first_delim = raw.find(['/', '?', '#']).unwrap_or(raw.len());
    if raw[..first_delim].contains(':') {
        return Err(UrlBlockedDiagnostic::new(
            UrlContext::Media,
            "invalid scheme prefix in relative URL",
            raw,
        ));
    }
    Ok(())
}

/// Validate a navigation URL (`openUrl`).
///
/// Allowed:
/// - `https:` / `http:` with `//`, non-empty host, no userinfo
/// - `mailto:` (non-empty target)
/// - `tel:` (non-empty target)
pub fn validate_navigation_url(raw: &str) -> Result<(), UrlBlockedDiagnostic> {
    precheck_raw(raw, UrlContext::Navigation)?;
    if raw.starts_with("//") {
        return Err(UrlBlockedDiagnostic::new(
            UrlContext::Navigation,
            "protocol-relative URL is disallowed",
            raw,
        ));
    }
    let Some((scheme, rest)) = split_scheme(raw) else {
        return Err(UrlBlockedDiagnostic::new(
            UrlContext::Navigation,
            "relative or schemeless navigation URL is disallowed",
            raw,
        ));
    };
    let lower = scheme.to_ascii_lowercase();
    match lower.as_str() {
        "http" | "https" => validate_http_authority(rest, UrlContext::Navigation, raw),
        "mailto" => {
            if rest.is_empty() {
                return Err(UrlBlockedDiagnostic::new(
                    UrlContext::Navigation,
                    "mailto URL target is empty",
                    raw,
                ));
            }
            Ok(())
        }
        "tel" => {
            if rest.is_empty() {
                return Err(UrlBlockedDiagnostic::new(
                    UrlContext::Navigation,
                    "tel URL target is empty",
                    raw,
                ));
            }
            Ok(())
        }
        _ => Err(UrlBlockedDiagnostic::new(
            UrlContext::Navigation,
            "disallowed navigation URL scheme",
            raw,
        )),
    }
}
