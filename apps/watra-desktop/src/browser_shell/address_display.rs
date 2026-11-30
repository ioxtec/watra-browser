pub(super) fn is_blank(raw: &str) -> bool {
    raw.starts_with("data:") || raw == "about:blank"
}

/// Keep the idle label compact while preserving the host and any explicit port.
pub(super) fn location_label(raw: &str) -> String {
    let Ok(url) = url::Url::parse(raw) else {
        return raw.to_owned();
    };
    let Some(host) = url.host_str() else {
        return raw.to_owned();
    };
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// Render international characters in a web URL without changing its navigable form.
pub(super) fn format(raw: &str, new_tab_label: &str) -> String {
    if is_blank(raw) {
        return new_tab_label.to_owned();
    }
    let Some((scheme, remainder)) = raw.split_once("://") else {
        return raw.to_owned();
    };
    if !matches!(scheme, "http" | "https") {
        return raw.to_owned();
    }
    // The authority remains byte-for-byte unchanged; only the path, query and fragment
    // may contain percent-encoded UTF-8 that is safe to show as text.
    let authority_end = remainder.find(['/', '?', '#']).unwrap_or(remainder.len());
    let split = scheme.len() + 3 + authority_end;
    let (authority, path) = raw.split_at(split);
    format!("{authority}{}", decode_unicode(path))
}

fn decode_unicode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut result = String::with_capacity(input.len());
    let mut index = 0;
    while index < bytes.len() {
        if let Some(byte) = escape_at(bytes, index).filter(|byte| *byte >= 0x80) {
            let start = index;
            let mut decoded = vec![byte];
            index += 3;
            while let Some(next) = escape_at(bytes, index).filter(|byte| *byte >= 0x80) {
                decoded.push(next);
                index += 3;
            }
            match std::str::from_utf8(&decoded) {
                Ok(text) if text.chars().all(safe_to_display) => result.push_str(text),
                _ => result.push_str(&input[start..index]),
            }
        } else {
            let character = input[index..].chars().next().expect("index is in bounds");
            result.push(character);
            index += character.len_utf8();
        }
    }
    result
}

fn escape_at(bytes: &[u8], index: usize) -> Option<u8> {
    if bytes.get(index) != Some(&b'%') {
        return None;
    }
    let high = bytes.get(index + 1)?.to_ascii_uppercase();
    let low = bytes.get(index + 2)?.to_ascii_uppercase();
    let hex = |digit| match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    };
    Some(hex(high)? << 4 | hex(low)?)
}

fn safe_to_display(character: char) -> bool {
    !character.is_control()
        && !matches!(
            character,
            '\u{034f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}'
        )
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn displays_utf8_path_characters_without_changing_escaped_delimiters() {
        assert_eq!(
            format(
                "https://pt.wikipedia.org/wiki/Wikip%C3%A9dia:P%C3%A1gina_principal%2Fextra",
                "New Tab"
            ),
            "https://pt.wikipedia.org/wiki/Wikipédia:Página_principal%2Fextra"
        );
    }

    #[test]
    fn leaves_authority_and_unsafe_sequences_encoded() {
        assert_eq!(
            format(
                "https://xn--bcher-kva.example/%E2%80%AE%C3%A9%20x",
                "New Tab"
            ),
            "https://xn--bcher-kva.example/%E2%80%AE%C3%A9%20x"
        );
        assert_eq!(
            format("https://example.com/%C3%28", "New Tab"),
            "https://example.com/%C3%28"
        );
    }

    #[test]
    fn labels_internal_blank_pages() {
        assert_eq!(format("about:blank", "New Tab"), "New Tab");
        assert_eq!(format("data:text/html,hello", "New Tab"), "New Tab");
    }
}
