//! libexpat 2.11.0 security fixes (2026-11-23) checked against the port
//! (brought to 2.11.0 parity, D-069) and the C oracle (vendored libexpat
//! 2.11.0). One group per CVE.
//!
//! - CVE-2026-124317 (libexpat#1492): `unknown_toUtf8` and
//!   `unknown_toUtf16` passed a multi-byte sequence that extends past the
//!   end of the input to the encoding's converter, which then read past
//!   the buffer. This is divergence Q-5 of the port, which never read past
//!   the buffer but stopped at a different place than C; since 2.11.0 C
//!   stops before the sequence and the port does the same
//!   (`xmldecl_unknown_diff` compares both on the reproducer).
//! - CVE-2026-134703 (#1519): with `XML_UNICODE` (UTF-16 output),
//!   converting non-native UTF-16 into an output with room for one unit
//!   could copy the high surrogate of a pair alone, so a character data or
//!   default handler saw an isolated surrogate. The port, like its C
//!   interface, reports UTF-8 only, so no handler can receive UTF-16; the
//!   UTF-16 to UTF-16 converter, used by the tokenizer tests only, follows
//!   2.11.0 and is compared with C on every string up to three units
//!   (`tok_diff`). The tests here run the upstream reproducer through the
//!   parser and the converter.
//! - CVE-2026-128241 (#1502): `xmlwf` truncated output paths that are
//!   symbolic links. The port has no `xmlwf`; nothing to check.

use std::sync::{Arc, Mutex};

use expat::internal::tok::{ConvertResult, Encoding, Utf16};
use expat::{EncodingInfo, ErrorCode, Events, Handler, Options, Parser};

// ---------------------------------------------------------------------------
// CVE-2026-124317

/// The map of the upstream reproducer (`test_misc_unknown_encoding_no_
/// source_overread`): ASCII, `\xC3` lead of 2, `\xA9` lead of 4, every
/// other byte malformed; `C3 A9` converts to `I`. The converter records
/// the length of every sequence it is given.
struct Q5(Arc<Mutex<Vec<usize>>>);

impl Handler for Q5 {
    const EVENTS: Events = Events::NONE;

    fn unknown_encoding(&mut self, name: &[u8]) -> Option<EncodingInfo> {
        assert_eq!(name, b"x-q5");
        let mut info = EncodingInfo::new();
        for (m, b) in info.map.iter_mut().zip(0..).take(128) {
            *m = b;
        }
        info.map[0xC3] = -2;
        info.map[0xA9] = -4;
        let seen = Arc::clone(&self.0);
        info.convert = Some(Box::new(move |seq: &[u8]| {
            seen.lock().expect("not poisoned").push(seq.len());
            if seq.starts_with(b"\xC3\xA9") {
                0x49
            } else {
                -1
            }
        }));
        Some(info)
    }
}

#[test]
fn cve_2026_124317_no_sequence_past_the_input() {
    let doc = b"<?xml \xC3\xA9?>";
    for buffer_api in [false, true] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut h = Q5(Arc::clone(&seen));
        let mut p = Parser::with_options([7; 16], Options::new().encoding(b"x-q5"));
        let r = if buffer_api {
            let space = p.buffer(doc.len()).expect("buffer");
            space[..doc.len()].copy_from_slice(doc);
            p.parse_buffer_with(&mut h, doc.len(), true)
        } else {
            p.parse_with(&mut h, doc, true)
        };
        // As in the upstream test: the declaration is an error.
        assert_eq!(r.map_err(|e| e.code()), Err(ErrorCode::XmlDecl));
        // The converter only saw whole sequences inside the document: the
        // two-byte `C3 A9`, never the four-byte sequence from `A9`, which
        // would extend past the end.
        let seen = seen.lock().expect("not poisoned");
        assert!(seen.iter().all(|&n| n == 2), "{seen:?}");
    }
}

// ---------------------------------------------------------------------------
// CVE-2026-134703

/// `<a>`, 1023 times `b`, U+1F600, `</a>` in UTF-16 of the given byte
/// order: the upstream reproducer (`test_misc_utf16_no_trailing_high_
/// surrogate`), where the pair straddles the end of a 1024-unit piece.
fn reproducer(big_endian: bool) -> Vec<u8> {
    let text = format!("<a>{}\u{1F600}</a>", "b".repeat(1023));
    text.encode_utf16()
        .flat_map(|u| {
            if big_endian {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            }
        })
        .collect()
}

#[derive(Default)]
struct Text(Vec<Vec<u8>>);

impl Handler for Text {
    const EVENTS: Events = Events::NONE.character_data(true);
    fn character_data(&mut self, data: &[u8]) {
        self.0.push(data.to_vec());
    }
}

#[test]
fn cve_2026_134703_parser_reports_whole_characters() {
    let expected = format!("{}\u{1F600}", "b".repeat(1023));
    for big_endian in [false, true] {
        let doc = reproducer(big_endian);
        for whole in [true, false] {
            let mut h = Text::default();
            let mut p = Parser::with_options(
                [7; 16],
                Options::new().encoding(if big_endian { b"UTF-16BE" } else { b"UTF-16LE" }),
            );
            if whole {
                assert_eq!(p.parse_with(&mut h, &doc, true), Ok(()));
            } else {
                // Byte by byte, as `XML_Parse64_SINGLE_BYTES` does.
                for (i, b) in doc.iter().enumerate() {
                    let last = i + 1 == doc.len();
                    assert_eq!(p.parse_with(&mut h, std::slice::from_ref(b), last), Ok(()));
                }
            }
            // Every piece is valid UTF-8 on its own: no piece ends inside
            // a character, so none carries half of the pair.
            for piece in &h.0 {
                assert!(std::str::from_utf8(piece).is_ok(), "{piece:?}");
            }
            assert_eq!(h.0.concat(), expected.as_bytes());
        }
    }
}

#[test]
fn cve_2026_134703_converter_never_splits_a_pair() {
    // U+1F600 as a surrogate pair, after one `b`, in both byte orders.
    for (enc, input) in [
        (Utf16::Big, &b"\x00b\xD8\x3D\xDE\x00"[..]),
        (Utf16::Little, &b"b\x00\x3D\xD8\x00\xDE"[..]),
    ] {
        for room in 0..=3 {
            let mut out = vec![0u16; room];
            let r = enc.to_utf16(input, &mut out);
            let written = &out[..r.written];
            // The high surrogate is never the last unit written.
            assert!(
                written
                    .last()
                    .is_none_or(|&u| !(0xD800..=0xDBFF).contains(&u)),
                "{enc:?} room {room}: {written:04x?}"
            );
            let expect = match room {
                0 => (ConvertResult::OutputExhausted, 0, 0),
                1 | 2 => (ConvertResult::OutputExhausted, 2, 1),
                _ => (ConvertResult::Completed, 6, 3),
            };
            assert_eq!((r.result, r.read, r.written), expect, "{enc:?} room {room}");
        }
    }
}
