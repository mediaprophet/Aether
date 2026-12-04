// Copyright (c) 2026 Timothy Charles Holborn.
// SPDX-License-Identifier: CC-BY-NC-ND-4.0
//! Fail-closed origin and context authorization for Ring C old-web pages calling
//! privileged Ring B Qualia/Sanctuary host channels across the IPC bridge.

use protocol::{CallerContext, MAX_CHANNEL_BYTES, MAX_ID_BYTES, MAX_ORIGIN_BYTES, ReplyError};
use std::net::Ipv6Addr;

/// Validates canonical `https://` web origin syntax (no wildcards, `opaque`/`null`,
/// userinfo, path, query, fragment, whitespace, or non-canonical default `:443`).
pub fn is_valid_https_web_origin(origin: &str) -> bool {
    if origin.is_empty()
        || origin.len() > MAX_ORIGIN_BYTES
        || origin.eq_ignore_ascii_case("null")
        || origin.eq_ignore_ascii_case("opaque")
        || origin.contains('*')
        || origin.contains('\\')
        || origin
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return false;
    }
    let Some(authority) = origin.strip_prefix("https://") else {
        return false;
    };
    if authority.is_empty()
        || authority.contains('/')
        || authority.contains('?')
        || authority.contains('#')
        || authority.contains('@')
    {
        return false;
    }
    let (host_ok, port_opt) = if let Some(rest) = authority.strip_prefix('[') {
        let Some((ip_text, tail)) = rest.split_once(']') else {
            return false;
        };
        let Ok(ip) = ip_text.parse::<Ipv6Addr>() else {
            return false;
        };
        let canonical = ip.to_string() == ip_text;
        let port_opt = if tail.is_empty() {
            None
        } else {
            let Some(p) = tail.strip_prefix(':') else {
                return false;
            };
            Some(p)
        };
        (canonical, port_opt)
    } else {
        let (host, port_opt) = match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        };
        let valid_host = !host.is_empty()
            && host.len() <= 253
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
            });
        (valid_host, port_opt)
    };
    if !host_ok {
        return false;
    }
    match port_opt {
        None => true,
        Some(text) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => {
            matches!(text.parse::<u16>(), Ok(port) if port != 0 && port != 443)
        }
        Some(_) => false,
    }
}

/// Fail-closed authorization gate for Ring C old-web pages attempting to invoke
/// privileged Ring B Qualia/Sanctuary host channels across the IPC bridge.
pub fn authorize_old_web_host_bridge(
    caller: &CallerContext,
    channel: &str,
    approved_origins: &[&str],
) -> Result<(), ReplyError> {
    if caller.private_browsing {
        return Err(ReplyError::Denied);
    }
    if caller.webview.is_empty()
        || caller.webview.len() > MAX_ID_BYTES
        || caller.webview.chars().any(char::is_control)
        || caller.pipeline.is_empty()
        || caller.pipeline.len() > MAX_ID_BYTES
        || caller.pipeline.chars().any(char::is_control)
    {
        return Err(ReplyError::Denied);
    }
    if channel.is_empty()
        || channel.len() > MAX_CHANNEL_BYTES
        || !channel
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(ReplyError::Denied);
    }
    if !is_valid_https_web_origin(&caller.origin) {
        return Err(ReplyError::Denied);
    }
    if approved_origins
        .iter()
        .any(|allowed| is_valid_https_web_origin(allowed) && *allowed == caller.origin)
    {
        Ok(())
    } else {
        Err(ReplyError::Denied)
    }
}
