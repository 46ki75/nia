//! Elmethis 0.3.0 checks URL references against an HTTPS base. Its Node 22
//! runtime uses [Ada 2.9.2](https://github.com/ada-url/ada/blob/v2.9.2/src/ada_idna.cpp),
//! whose label checks differ from the current URL Standard.

use std::sync::LazyLock;

use idna_mapping::{LEFT_OR_DUAL_JOINING_MASK, Mapper, RIGHT_OR_DUAL_JOINING_MASK, joining_type};
use parsec_url::{ParseError, Url, domain_to_ascii, normalize::nfc, punycode};
use percent_encoding::percent_decode_str;
use regex_lite::Regex;
use unicode_bidi::{BidiClass, bidi_class};
use unicode_ccc::{CanonicalCombiningClass, get_canonical_combining_class};
use unicode_general_category::{GeneralCategory, get_general_category};

use crate::elmethis::NonEmptyString;

static BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse("https://example.org/").expect("valid HTTPS base"));

pub(super) fn component_url(value: &str) -> Option<NonEmptyString> {
    // Unlike Rust, JavaScript trims the byte order mark but not NEXT LINE (U+0085).
    let value =
        value.trim_matches(|c: char| c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace()));
    let mut parsed = Url::parse_with_base(value, &BASE);
    let mut destination = value.to_owned();
    if !value.is_ascii() || value.contains('%') {
        // A newer parser may discard characters that Node 22 rejects, such
        // as U+3164 (HANGUL FILLER). Check the host before normalization.
        let input = value
            .trim_matches(|c| c <= ' ')
            .replace(['\t', '\r', '\n'], "");
        if let Some(host) = raw_host(&input) {
            let decoded = percent_decode_str(host.as_str()).decode_utf8().ok()?;
            let mapped = map_host(&decoded)?;
            if matches!(parsed, Err(ParseError::IdnaError)) {
                // Unicode 15.0 maps ẞ to ss, while 15.1 maps it to ß. An ASCII
                // rewrite would silently select a different host on one runtime.
                if decoded.contains('ẞ') {
                    return None;
                }
                destination.replace_range(original_host_range(value, host)?, &ascii_host(&mapped)?);
                parsed = Url::parse_with_base(&destination, &BASE);
            }
        }
    }
    let url = parsed.ok()?;
    if !matches!(url.protocol(), "http:" | "https:") {
        return None;
    }
    // The current standard passes ASCII hosts through. Check each A-label
    // once, whether supplied by Notion or encoded above for compatibility.
    for encoded in url
        .hostname()
        .split('.')
        .filter_map(|s| s.strip_prefix("xn--"))
    {
        let label = punycode::decode_to_string(encoded)?;
        if map_host(&label)? != label || nfc(&label) != label || !valid_label(&label) {
            return None;
        }
    }
    NonEmptyString::try_from(destination).ok()
}

// Only locate the unnormalized host. The URL parser still validates the whole
// reference. With an HTTPS base, `http:host` starts an authority but `https:host`
// is relative. Skip credentials, ports, IPv6 literals, paths and queries.
fn raw_host(input: &str) -> Option<regex_lite::Match<'_>> {
    static HOST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:http:[/\\]*|(?:https:)?[/\\]{2,})(?:[^/\\?#]*@)?([^:/\\?#]*)")
            .expect("valid host capture")
    });
    let host = HOST.captures(input)?.get(1)?;
    (!host.as_str().starts_with('[')).then_some(host)
}

// Translate the parser's byte offsets back to the original reference. Emitting
// the preprocessed URL could expose trailing path whitespace to Elmethis's trim.
fn original_host_range(value: &str, host: regex_lite::Match<'_>) -> Option<std::ops::Range<usize>> {
    let mut offsets = value
        .bytes()
        .enumerate()
        .skip_while(|&(_, b)| b <= b' ')
        .filter_map(|(i, b)| (!matches!(b, b'\t' | b'\r' | b'\n')).then_some(i))
        .skip(host.start())
        .take(host.len());
    let start = offsets.next()?;
    let end = offsets.last().unwrap_or(start) + 1;
    Some(start..end)
}

fn map_host(host: &str) -> Option<String> {
    // idna_mapping 1.0 has Unicode 15.1 data. CJK Extension I is the only
    // newly allowed range compared with Ada 2.9.2's Unicode 15.0 tables.
    let mapped: String = Mapper::new(host.chars(), false).collect();
    // Replacing an empty host would let a path segment become the authority.
    if mapped.is_empty() || mapped.contains(|c| matches!(c, '\u{fffd}' | '\u{2ebf0}'..='\u{2ee5d}'))
    {
        return None;
    }
    Some(mapped)
}

fn ascii_host(mapped: &str) -> Option<String> {
    let mut host = String::new();
    for (index, label) in mapped.split('.').enumerate() {
        if index != 0 {
            host.push('.');
        }
        if label.is_ascii() {
            host.push_str(label);
        } else {
            if label.starts_with("xn--") {
                return None;
            }
            host.push_str("xn--");
            host.push_str(&punycode::encode_str(&nfc(label))?);
        }
    }
    // Reject decoded URL delimiters before inserting the host into the reference.
    domain_to_ascii(&host).ok()
}

fn valid_label(label: &str) -> bool {
    use GeneralCategory::{EnclosingMark, NonspacingMark, SpacingMark, Unassigned};

    let Some(first) = label.chars().next() else {
        return false;
    };
    if matches!(
        get_general_category(first),
        EnclosingMark | NonspacingMark | SpacingMark
    ) {
        return false;
    }
    // Ada's is_label_valid returns the first joiner's context result. A ZWJ
    // requires a preceding virama; ZWNJ also permits joining letters on both sides.
    if let Some((index, joiner)) = label.match_indices(['\u{200c}', '\u{200d}']).next() {
        let before = &label[..index];
        if before.chars().next_back().is_some_and(|c| {
            get_general_category(c) != Unassigned
                && get_canonical_combining_class(c) == CanonicalCombiningClass::Virama
        }) {
            return true;
        }
        let after = &label[index + joiner.len()..];
        return joiner == "\u{200c}"
            && before.chars().any(|c| joins(c, LEFT_OR_DUAL_JOINING_MASK))
            && after.chars().any(|c| joins(c, RIGHT_OR_DUAL_JOINING_MASK));
    }
    supported_direction(label)
}

// Limit modern joining types to the ranges in Ada 2.9.2's joining tables.
fn joins(c: char, mask: idna_mapping::JoiningTypeMask) -> bool {
    matches!(c as u32, 0x620..=0x766 | 0x850..=0x855 | 0x8a0 | 0x8a2..=0x8ad
        | 0x1807..=0x1877 | 0x1887..=0x18aa | 0xa840..=0xa872)
        && joining_type(c).to_mask().intersects(mask)
}

fn supported_direction(label: &str) -> bool {
    use BidiClass::{AL, AN, BN, CS, EN, ES, ET, L, NSM, ON, R};

    let classes = label.chars().map(|c| match c {
        // These marks changed from NSM to L after Ada's Unicode 13 table.
        '\u{1734}' | '\u{1171e}' => Some(NSM),
        _ if get_general_category(c) == GeneralCategory::Unassigned => None,
        _ => Some(bidi_class(c)),
    });
    // Unlike domain-wide UTS #46, Ada 2.9.2 applies bidi checks per label.
    if !classes.clone().any(|d| matches!(d, Some(R | AL | AN))) {
        return true;
    }
    let mut reversed = classes.clone().rev();
    let last = reversed.find(|&d| d != Some(NSM)).flatten();
    if classes.into_iter().next() == Some(Some(L)) {
        // Ada checks only the characters preceding the final non-mark here.
        return reversed.all(|d| matches!(d, Some(L | EN | ES | CS | ET | ON | BN | NSM)));
    }
    let Some(last @ (R | AL | EN | AN)) = last else {
        return false;
    };
    let mut european = last == EN;
    let mut arabic = last == AN;
    for direction in reversed {
        match direction {
            Some(EN) => european = true,
            Some(AN) => arabic = true,
            Some(R | AL | ES | CS | ET | ON | BN | NSM) => (),
            _ => return false,
        }
    }
    !(european && arabic)
}
