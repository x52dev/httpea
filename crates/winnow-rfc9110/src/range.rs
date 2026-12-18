use winnow::{
    prelude::*,
    stream::{Compare, Stream, StreamIsPartial},
    token::take_while,
};

use crate::{is_field_value_byte, parse_token};

/// Parses a `Range` field value.
///
/// For `bytes`, checks the syntax and order of each pair of positions. A valid
/// range can be unsatisfiable for a given representation. For other units,
/// checks only the generic `other-range` syntax.
///
/// Ignores empty list elements and accepts spaces and tabs around elements.
/// At least one nonempty element is required.
///
/// # BNF
///
/// ```text
/// Range            = ranges-specifier
/// ranges-specifier = range-unit "=" range-set
/// range-unit       = token
/// range-set        = 1#range-spec
/// range-spec       = int-range / suffix-range / other-range
/// int-range        = 1*DIGIT "-" [ 1*DIGIT ]
/// suffix-range     = "-" 1*DIGIT
/// other-range      = 1*( %x21-2B / %x2D-7E )
/// ```
///
/// # Examples
///
/// ```
/// use winnow::Parser as _;
/// use winnow_rfc9110::parse_range;
///
/// assert_eq!(parse_range.parse(&b"bytes=0-499, -500"[..]), Ok(()));
/// assert!(parse_range.parse(&b"bytes=500-499"[..]).is_err());
///
/// let (rest, value) = parse_range.take().parse_peek(&b"items=first,last\r\n"[..]).unwrap();
/// assert_eq!(value, b"items=first,last");
/// assert_eq!(rest, b"\r\n");
/// ```
///
/// See [RFC 9110 §14.1](https://datatracker.ietf.org/doc/html/rfc9110#section-14.1),
/// [§14.2](https://datatracker.ietf.org/doc/html/rfc9110#section-14.2), and
/// [§5.6.1.2](https://datatracker.ietf.org/doc/html/rfc9110#section-5.6.1.2).
#[inline]
pub fn parse_range<I>(input: &mut I) -> ModalResult<()>
where
    I: Stream<Token = u8> + StreamIsPartial + Compare<u8>,
    I::Slice: AsRef<[u8]>,
{
    let unit = parse_token.take().parse_next(input)?;
    b'='.parse_next(input)?;

    let bytes = unit.as_ref().eq_ignore_ascii_case(b"bytes");

    take_while(1.., is_field_value_byte)
        .verify(|set: &I::Slice| valid_range_set(set.as_ref(), bytes))
        .void()
        .parse_next(input)
}

fn valid_range_set(set: &[u8], bytes: bool) -> bool {
    // The field scanner admits only SP and HTAB as ASCII whitespace.
    let mut found = false;

    for spec in set.split(|&byte| byte == b',').map(<[u8]>::trim_ascii) {
        if spec.is_empty() {
            continue;
        }

        let valid = if bytes {
            valid_byte_range(spec)
        } else {
            spec.iter().all(u8::is_ascii_graphic)
        };

        if !valid {
            return false;
        }

        found = true;
    }

    found
}

fn valid_byte_range(spec: &[u8]) -> bool {
    let Some(dash) = spec.iter().position(|&byte| byte == b'-') else {
        return false;
    };

    let first = &spec[..dash];
    let last = &spec[dash + 1..];

    if !first.iter().all(u8::is_ascii_digit) || !last.iter().all(u8::is_ascii_digit) {
        return false;
    }

    match (first, last) {
        ([], []) => false,
        ([], _) | (_, []) => true,
        _ => decimal_key(first) <= decimal_key(last),
    }
}

// Compare significant digit counts first, then digits. Positions have no size limit.
fn decimal_key(mut digits: &[u8]) -> (usize, &[u8]) {
    while let Some(rest) = digits.strip_prefix(b"0") {
        digits = rest;
    }

    (digits.len(), digits)
}

#[cfg(test)]
mod tests {
    use winnow::stream::BStr;

    use super::*;

    macro_rules! assert_parses {
        ($parser:expr, $input:expr $(,)?) => {{
            let input = $input;
            let result = ($parser).parse(AsRef::<[u8]>::as_ref(&input));

            assert!(
                result.is_ok(),
                "{} rejected {input:?}: {result:?}",
                stringify!($parser)
            );
        }};
        ($parser:expr, $input:expr => $expected:expr $(,)?) => {
            assert_eq!(($parser).parse_peek($input), Ok($expected))
        };
    }

    macro_rules! assert_rejects {
        ($parser:expr, $input:expr $(,)?) => {
            assert_rejects!(@check $parser, $input, parse)
        };
        ($parser:expr, $input:expr, allow_remaining $(,)?) => {
            assert_rejects!(@check $parser, $input, parse_peek)
        };
        (@check $parser:expr, $input:expr, $method:ident) => {{
            let input = $input;
            let result = ($parser).$method(AsRef::<[u8]>::as_ref(&input));

            assert!(result.is_err(), "{} accepted {input:?}: {result:?}", stringify!($parser));
        }};
    }

    #[test]
    fn parses_byte_ranges() {
        assert_parses!(parse_range, "bytes=0-499");
        assert_parses!(parse_range, "bytes=500-999");
        assert_parses!(parse_range, "bytes=-500");
        assert_parses!(parse_range, "bytes=9500-");
        assert_parses!(parse_range, "bytes=0-0,-1");
        assert_parses!(parse_range, "bytes=500-600,601-999");
        assert_parses!(parse_range, "bytes=500-700,601-999");
        assert_parses!(parse_range, "bytes=500-700,700-999");
        assert_parses!(parse_range, "BYTES=0-499");
        assert_parses!(parse_range, "bYtEs=0-499");
        assert_parses!(parse_range, "bytes=0001-002");
        assert_parses!(parse_range, "bytes=0001-1");
        assert_parses!(parse_range, "bytes=0-000");
        assert_parses!(parse_range, "bytes=-0");
        assert_parses!(parse_range, "bytes=999-1000");
        assert_parses!(parse_range, "bytes=500-999,0-499");
    }

    #[test]
    fn parses_range_lists_with_whitespace_and_empty_elements() {
        assert_parses!(parse_range, "bytes= 0-499");
        assert_parses!(parse_range, "bytes=0-499, 500-999");
        assert_parses!(parse_range, "bytes=0-499 \t,\t 500-999");
        assert_parses!(parse_range, "bytes=,0-499");
        assert_parses!(parse_range, "bytes= \t, 0-499");
        assert_parses!(parse_range, "bytes=0-499,");
        assert_parses!(parse_range, "bytes=0-499, ,\t-500,");
        assert_parses!(parse_range, "bytes=,,0-499,,");
    }

    #[test]
    fn parses_extension_range_units() {
        assert_parses!(parse_range, "items=0-9");
        assert_parses!(parse_range, "example=first:last,next");
        assert_parses!(parse_range, "example=alpha/beta;version=1");
        assert_parses!(parse_range, "example=\"value\"");
        assert_parses!(parse_range, "x-custom=,first, ,last,");
        assert_parses!(parse_range, "bytesx=!+-~");

        assert_rejects!(parse_range, "items=, ,\t,");
        assert_rejects!(parse_range, "items=first last");
        assert_rejects!(parse_range, "items=first\x7f");
        assert_rejects!(parse_range, b"items=\x80");
    }

    #[test]
    fn parses_large_range_numbers_without_overflow() {
        assert_parses!(parse_range, "bytes=0-18446744073709551616");
        assert_parses!(parse_range, "bytes=18446744073709551616-");
        assert_parses!(parse_range, "bytes=-18446744073709551616");
        assert_parses!(
            parse_range,
            "bytes=18446744073709551616-18446744073709551617"
        );
        assert_parses!(
            parse_range,
            "bytes=00018446744073709551616-18446744073709551616"
        );
    }

    #[test]
    fn http_range_pr_16_cases() {
        // Additional inputs from https://github.com/bancek/rust-http-range/pull/16.
        // A range can have valid syntax even when it selects no bytes from a file.
        let huge = "99999999999999999999999999999";
        let zeros = "0".repeat(50);
        let lower = "999999999999999999998";
        let upper = "999999999999999999999";
        let max = u64::MAX;
        let before_max = max - 1;

        assert_parses!(parse_range, "bytes=10-");
        assert_parses!(parse_range, "bytes=10-15");
        assert_parses!(parse_range, format!("bytes=0-{huge}"));
        assert_parses!(parse_range, format!("bytes=-{huge}"));
        assert_parses!(parse_range, format!("bytes={huge}-"));
        assert_parses!(parse_range, format!("bytes={huge}-{huge}"));
        assert_parses!(parse_range, format!("bytes={huge}-, 0-5"));
        assert_parses!(parse_range, format!("bytes=20-{huge}, 0-5"));
        assert_parses!(parse_range, format!("bytes={lower}-{zeros}{upper}, 0-5"));
        assert_parses!(parse_range, format!("bytes=-{zeros}0"));
        assert_parses!(parse_range, format!("ByTeS={zeros}0-{zeros}5, -{zeros}0"));
        assert_parses!(parse_range, format!("bytes=0-{before_max}"));
        assert_parses!(parse_range, format!("bytes={before_max}-{max}"));
        assert_parses!(parse_range, format!("bytes={max}-{max}"));

        assert_rejects!(parse_range, "bytes=   ");
        assert_rejects!(parse_range, "bytes= , , ");
        assert_rejects!(parse_range, "bytes=- 3");
        assert_rejects!(parse_range, "bytes=20-10, 0-5");
        assert_rejects!(parse_range, "bytes=20-abc, 0-5");
        assert_rejects!(parse_range, format!("bytes={zeros}{upper}-{lower}"));
        assert_rejects!(parse_range, "bytes=0-1\r");
        assert_rejects!(parse_range, b"bytes=0-1,\xff");
    }

    #[test]
    fn rejects_invalid_range_values() {
        assert_rejects!(parse_range, "");
        assert_rejects!(parse_range, "bytes");
        assert_rejects!(parse_range, "=0-499");
        assert_rejects!(parse_range, "bytes =0-499");
        assert_rejects!(parse_range, "bytes=");
        assert_rejects!(parse_range, "bytes=,");
        assert_rejects!(parse_range, "bytes=, ,\t,");
        assert_rejects!(parse_range, "bytes=0");
        assert_rejects!(parse_range, "bytes=-");
        assert_rejects!(parse_range, "bytes=--1");
        assert_rejects!(parse_range, "bytes=+0-1");
        assert_rejects!(parse_range, "bytes=1-0");
        assert_rejects!(parse_range, "bytes=002-0001");
        assert_rejects!(parse_range, "bytes=1000-999");
        assert_rejects!(
            parse_range,
            "bytes=18446744073709551617-18446744073709551616"
        );
        assert_rejects!(parse_range, "bytes=0-499, 999-500");
        assert_rejects!(parse_range, "bytes=0-1-2");
        assert_rejects!(parse_range, "bytes=first:last");
        assert_rejects!(parse_range, "BYTES=first:last");
        assert_rejects!(parse_range, "bytes=0 -499");
        assert_rejects!(parse_range, "bytes=0- 499");
        assert_rejects!(parse_range, "bytes=0-499 -500");
        assert_rejects!(parse_range, "bytes=0-499\n");
    }

    #[test]
    fn rejects_invalid_range_list_members_before_the_field_ends() {
        assert_rejects!(parse_range, "bytes=0-499, 999-500\r\n", allow_remaining);
        assert_rejects!(parse_range, "bytes=0-499, invalid\r\n", allow_remaining);
        assert_rejects!(parse_range, "bytes=0-499, 500-abc\r\n", allow_remaining);
        assert_rejects!(parse_range, "items=first, two words\r\n", allow_remaining);
    }

    #[test]
    fn range_parser_preserves_the_remaining_input() {
        let value = b"bytes=0-499, -500\r\nnext";

        assert_parses!(parse_range, &value[..] => (&b"\r\nnext"[..], ()));

        assert_parses!(
            parse_range.take(), BStr::new(value)
                => (BStr::new(b"\r\nnext"), &b"bytes=0-499, -500"[..]),
        );
    }

    // Range input cases from Actix Web and PR #4430.
    //
    // Sources at commit `a9c1e07718d19d095e44153efe74d59e01c78ee2`:
    // - <https://github.com/actix/actix-web/blob/a9c1e07718d19d095e44153efe74d59e01c78ee2/actix-files/src/range.rs>
    // - <https://github.com/actix/actix-web/blob/a9c1e07718d19d095e44153efe74d59e01c78ee2/actix-files/src/lib.rs>
    // - <https://github.com/actix/actix-web/blob/a9c1e07718d19d095e44153efe74d59e01c78ee2/actix-web/src/http/header/range.rs>
    // - <https://github.com/actix/actix-web/blob/a9c1e07718d19d095e44153efe74d59e01c78ee2/actix-files/tests/range_methods.rs>
    // - <https://github.com/actix/actix-web/blob/a9c1e07718d19d095e44153efe74d59e01c78ee2/actix-files/tests/encoding.rs>
    // - <https://github.com/actix/actix-web/pull/4430>
    //
    // These tests check header syntax. File lengths, request methods, preconditions,
    // and response headers and bodies are checked by callers.

    #[test]
    fn actix_files_range_parser_cases() {
        // Actix rejects this range for a zero-length file. Its syntax is valid.
        assert_parses!(parse_range, "bytes=1-");
        assert_parses!(parse_range, "bytes=0-9");
        assert_parses!(parse_range, "bytes=0-");
        assert_parses!(parse_range, "bytes=5-");
        assert_parses!(parse_range, "bytes=0-20");
        assert_parses!(parse_range, "bytes=15-,0-5");
        assert_parses!(parse_range, "bytes=1-2,5-");
        assert_parses!(parse_range, "bytes=-2 , 7-");
        assert_parses!(parse_range, "bytes=0-0 ,2-2, 7-");
        assert_parses!(parse_range, "bytes=-5");
        assert_parses!(parse_range, "bytes=-15");
        assert_parses!(parse_range, "bytes=0-499");
        assert_parses!(parse_range, "bytes=500-999");
        assert_parses!(parse_range, "bytes=-500");
        assert_parses!(parse_range, "bytes=9500-");
        assert_parses!(parse_range, "bytes=0-0,-1");
        assert_parses!(parse_range, "bytes=500-600,601-999");
        assert_parses!(parse_range, "bytes=500-700,601-999");
        assert_parses!(parse_range, "bytes=   1-2   ,  4-5, 7-8 , ,,");

        assert_rejects!(parse_range, "");
        assert_rejects!(parse_range, "foo");
        assert_rejects!(parse_range, "bytes=");
        assert_rejects!(parse_range, "bytes=7");
        assert_rejects!(parse_range, "bytes= 7 ");
        assert_rejects!(parse_range, "bytes=5-4");
        assert_rejects!(parse_range, "bytes=0-2,5-4");
        assert_rejects!(parse_range, "bytes=2-5,4-3");
        assert_rejects!(parse_range, "bytes=--5,4--3");
        assert_rejects!(parse_range, "bytes=A-");
        assert_rejects!(parse_range, "bytes=A- ");
        assert_rejects!(parse_range, "bytes=A-Z");
        assert_rejects!(parse_range, "bytes= -Z");
        assert_rejects!(parse_range, "bytes=5-Z");
        assert_rejects!(parse_range, "bytes=Ran-dom, garbage");
        assert_rejects!(parse_range, "bytes=0x01-0x02");
        assert_rejects!(parse_range, "bytes=         ");
        assert_rejects!(parse_range, "bytes= , , ,   ");
    }

    #[test]
    fn actix_pr_4430_allows_list_whitespace() {
        assert_parses!(parse_range, "bytes=0-1");
        assert_parses!(parse_range, "bytes=-2");
        assert_parses!(parse_range, "bytes=8-");
        assert_parses!(parse_range, "bytes=0-1, 2-3");
        assert_parses!(parse_range, "bytes= 0-1 \t,\t 2-3 \t");
        assert_parses!(parse_range, "bytes= -2 \t,\t 0-1");
        assert_parses!(parse_range, "bytes= 8- \t,\t 0-1");
        assert_parses!(parse_range, "bytes=20-30, 0-1");
        assert_parses!(parse_range, "bytes=, 0-1 , , 2-3,");
    }

    #[test]
    fn actix_pr_4430_rejects_malformed_positions() {
        // Signed positions, including a malformed range beyond the file length.
        assert_rejects!(parse_range, "bytes=+0-+1");
        assert_rejects!(parse_range, "bytes=+0-1");
        assert_rejects!(parse_range, "bytes=0-+1");
        assert_rejects!(parse_range, "bytes=+0-");
        assert_rejects!(parse_range, "bytes=-+1");
        assert_rejects!(parse_range, "bytes=0-1, +2-3");
        assert_rejects!(parse_range, "bytes=20-+30, 0-1");

        // Spaces and tabs inside integer, suffix, and open-ended ranges.
        assert_rejects!(parse_range, "bytes=0 - 1");
        assert_rejects!(parse_range, "bytes=0 -1");
        assert_rejects!(parse_range, "bytes=0- 1");
        assert_rejects!(parse_range, "bytes=0\t-\t1");
        assert_rejects!(parse_range, "bytes=0 -");
        assert_rejects!(parse_range, "bytes=- 1");
        assert_rejects!(parse_range, "bytes=-\t1");
        assert_rejects!(parse_range, "bytes=0-1, 2 -3");
        assert_rejects!(parse_range, "bytes=20 -30, 0-1");

        // Extra hyphens, non-breaking spaces, and non-ASCII digits.
        assert_rejects!(parse_range, "bytes=20--30, 0-1");
        assert_rejects!(parse_range, "bytes=\u{a0}0-1");
        assert_rejects!(parse_range, "bytes=0-\u{a0}1");
        assert_rejects!(parse_range, "bytes=\u{660}-\u{661}");

        // PR #4430 replaces this previously accepted input with valid list spacing.
        assert_rejects!(parse_range, "bytes=   1 -2   ,  4- 5, 7 - 8 , ,,");
    }

    #[test]
    fn actix_web_range_header_cases() {
        assert_parses!(parse_range, "bytes=1-100");
        assert_parses!(parse_range, "bytes=1-100,200-");
        assert_parses!(parse_range, "bytes=1-100,-100");
        assert_parses!(parse_range, "bytes=1-100, ,,-100");
        assert_parses!(parse_range, "custom=1-100,-100");
        assert_parses!(parse_range, "custom=abcd");
        assert_parses!(parse_range, "custom=xxx-yyy");

        // Display output is checked as header input.
        assert_parses!(parse_range, "bytes=0-1000,2000-");
        assert_parses!(parse_range, "custom=1-xxx");

        assert_rejects!(parse_range, "bytes=1-a,-");
        assert_rejects!(parse_range, "bytes=1-2-3");
        assert_rejects!(parse_range, "abc");
        assert_rejects!(parse_range, "bytes=1-100=");
        assert_rejects!(parse_range, "bytes=");
        assert_rejects!(parse_range, "custom=");
        assert_rejects!(parse_range, "=1-100");

        // The typed Actix header drops malformed members. This validator rejects them.
        assert_rejects!(parse_range, "bytes=1-100,-");
        assert_rejects!(parse_range, "bytes= 1-100 , 101-xxx,  200- ");
    }

    #[test]
    fn actix_web_byte_range_spec_cases() {
        // Inputs from ByteRangeSpec::to_satisfiable_range tests. Syntax validation
        // does not clip bounds to a file length or reject a zero suffix length.
        assert_parses!(parse_range, "bytes=0-0");
        assert_parses!(parse_range, "bytes=1-2");
        assert_parses!(parse_range, "bytes=1-5");
        assert_parses!(parse_range, "bytes=3-3");
        assert_parses!(parse_range, "bytes=0-");
        assert_parses!(parse_range, "bytes=2-");
        assert_parses!(parse_range, "bytes=3-");
        assert_parses!(parse_range, "bytes=5-");
        assert_parses!(parse_range, "bytes=-2");
        assert_parses!(parse_range, "bytes=-1");
        assert_parses!(parse_range, "bytes=-5");
        assert_parses!(parse_range, "bytes=-0");

        assert_rejects!(parse_range, "bytes=2-1");
    }

    #[test]
    fn actix_files_request_range_cases() {
        // Cases from NamedFile responses, preconditions, compression, and HTTP methods.
        assert_parses!(parse_range, "bytes=10-20");
        assert_parses!(parse_range, "bytes=999999999-");
        assert_parses!(parse_range, "Bytes=2-4");
        assert_parses!(parse_range, "BYTES=2-4");
        assert_parses!(parse_range, "bYtEs=2-4");
        assert_parses!(parse_range, "bytes=2-4");
        assert_parses!(parse_range, "items=2-4");
        assert_parses!(parse_range, "BYTESX=2-4");
        assert_parses!(parse_range, "items=first");
        assert_parses!(parse_range, "items=100-200");
        assert_parses!(parse_range, "bytes=100-200");

        assert_rejects!(parse_range, "bytes=1-0");
        assert_rejects!(parse_range, "bytes=10-5");
    }
}
