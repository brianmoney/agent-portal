//! Agent URL parsing shared by the desktop canvas, the Android host stub and
//! the "open in browser" command. Plain HTTP(S) only, never embedded
//! credentials; loopback sessions are origin-scoped, so `localhost` becomes
//! `127.0.0.1` (PLAN.md §3).

use url::Url;

use crate::error::{AppError, Result};

pub(crate) fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        // Skip "\x1b[…m" colour sequences.
        if chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        }
    }
    out
}

fn extract_url_token(text: &str) -> &str {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let start = lower
        .find("https://")
        .or_else(|| lower.find("http://"))
        .or_else(|| lower.find("ohmydsh://"));
    match start {
        Some(index) if index > 0 => trimmed[index..]
            .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')'))
            .next()
            .unwrap_or("")
            .trim_end_matches([',', '.', ';']),
        _ => trimmed.split_whitespace().next().unwrap_or(""),
    }
}

/// Parse and normalise an agent canvas URL.
///
/// Plain HTTP(S) only, never with embedded credentials. Accepts:
/// - loopback base URLs (`http://127.0.0.1:<port>/`; `localhost` is rewritten
///   to `127.0.0.1` because agent sessions are origin-scoped, PLAN.md §3);
/// - tailnet-host URLs (base URLs exported by an agent, or one-time pairing
///   links like ohmydsh phone-pair `https://<tailnet-host>/app/pair#<code>`).
///
/// Accepts what a person types: a missing scheme defaults to `http://`.
pub(crate) fn parse_agent_url(raw: &str) -> Result<Url> {
    // Pull the URL out of pasted terminal text (e.g. a DSH "dsh web: http://…"
    // line) so a full output line can be pasted into the canvas bar.
    let stripped = strip_ansi(raw);
    let trimmed = extract_url_token(&stripped);
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "enter an agent URL, e.g. http://127.0.0.1:43181/".into(),
        ));
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let mut parsed = Url::parse(&with_scheme)
        .map_err(|e| AppError::InvalidInput(format!("invalid agent URL '{raw}': {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(AppError::InvalidInput(format!(
                "unsupported URL scheme '{other}': agent URLs must be http(s)"
            )))
        }
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::InvalidInput(
            "agent URL must not embed credentials".into(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::InvalidInput("agent URL has no host".into()))?
        .to_string();
    if host == "localhost" {
        parsed
            .set_host(Some("127.0.0.1"))
            .map_err(|_| AppError::InvalidInput("could not normalise localhost".into()))?;
    } else if is_loopback_host(&host) && parsed.port().is_none() {
        return Err(AppError::InvalidInput(
            "loopback agent URL must include its local port, e.g. http://127.0.0.1:43181/".into(),
        ));
    }
    Ok(parsed)
}
