//! The string half of `html/template`'s JavaScript escaping, for `/config.json`.
//!
//! `/config.json` (**D-79**) was the second delivery of the old station page's inline
//! `<script type="application/json">` block, and both escaped strings with Go's
//! `jsStrEscaper` so a client could not tell which one it read. The block left with the old
//! page; the endpoint keeps its bytes, so it keeps this table. Its output is valid JSON: it
//! is a superset of what JSON requires, also escaping `/`, `` ` `` and `+`.
//!
//! The number half (`jsValEscaper`, with its padding and exponent spelling) existed only
//! for the block's two coordinates, and went with it.

/// Go's `jsStrReplacementTable` (`go1.26/src/html/template/js.go:333`), plus the low-Unicode
/// table `replace` consults first (`:319`).
///
/// Every HTML-special byte becomes a `\uXXXX` escape, which is what
/// `jsStrReplacementTable`'s own comment says it is for: "Encode HTML specials as hex so the
/// output can be embedded in HTML attributes without further encoding".
///
/// The two tables are **one** function here because Go consults them in a fixed order --
/// `lowUnicodeReplacementTable` wins for every rune below `0x20` -- so a reader who needs to
/// check one byte against Go reads one `match` instead of two.
fn push_js_escaped(out: &mut String, c: char) {
    let named = match c {
        '\t' => Some(r"\t"),
        '\n' => Some(r"\n"),
        '\u{c}' => Some(r"\f"),
        '\r' => Some(r"\r"),
        '"' => Some(r"\u0022"),
        '`' => Some(r"\u0060"),
        '&' => Some(r"\u0026"),
        '\'' => Some(r"\u0027"),
        '+' => Some(r"\u002b"),
        '/' => Some(r"\/"),
        '<' => Some(r"\u003c"),
        '>' => Some(r"\u003e"),
        '\\' => Some(r"\\"),
        // `replace` escapes the two line terminators that are legal in a JSON string and
        // illegal in a JavaScript string literal.
        '\u{2028}' => Some(r"\u2028"),
        '\u{2029}' => Some(r"\u2029"),
        _ => None,
    };
    if let Some(named) = named {
        out.push_str(named);
        return;
    }
    // Every remaining control character below `0x20`. Go spells them `\u000e` and so on,
    // lower-case and four digits, which is what `lowUnicodeReplacementTable` holds for the
    // ones it does not name.
    if (c as u32) < 0x20 {
        out.push_str(&format!("\\u{:04x}", c as u32));
        return;
    }
    out.push(c);
}

/// Go's `jsStrEscaper`: a value safe between quotes in a JavaScript string literal.
///
/// The output carries no HTML-special byte, which is what makes composing it with
/// [`crate::escape::GoHtmlEscaper`] a no-op.
pub fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        push_js_escaped(&mut out, c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_strings_escape_every_html_special() {
        assert_eq!(
            js_string("Bob's \"Weather\" & Co"),
            r"Bob\u0027s \u0022Weather\u0022 \u0026 Co"
        );
        assert_eq!(js_string("</script>"), r"\u003c\/script\u003e");
        assert_eq!(js_string("a+b"), r"a\u002bb");
        assert_eq!(js_string("a\\b"), r"a\\b");
        assert_eq!(js_string("a/b"), r"a\/b");
        assert_eq!(js_string("a`b"), r"a\u0060b");
        assert_eq!(js_string("tab\there"), r"tab\there");
        assert_eq!(js_string("contract-radar-token"), "contract-radar-token");
        assert_eq!(js_string("\u{0}\u{1b}"), r"\u0000\u001b");
        assert_eq!(js_string("\u{2028}\u{2029}"), r"\u2028\u2029");
    }

    /// Nothing an HTML escaper would touch survives, so the output is safe in a page too.
    #[test]
    fn a_js_string_carries_no_html_special_byte() {
        for s in [
            "Bob's \"Weather\" & Co",
            "</script>",
            "'; alert(1); //",
            "a+b",
            "\u{0}\u{1f}\u{2028}",
            "café",
        ] {
            let escaped = js_string(s);
            assert!(
                !escaped.contains(['"', '\'', '&', '<', '>', '+', '\0']),
                "{s:?} -> {escaped:?}"
            );
            assert_eq!(
                crate::escape::escape(&escaped),
                escaped,
                "the HTML escaper must be a no-op over a JS string"
            );
        }
    }
}
