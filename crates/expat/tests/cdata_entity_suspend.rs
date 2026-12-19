//! Suspending inside a CDATA section of an internal entity (D-077,
//! CVE-2026-141596, libexpat PR #1545): the parse resumes inside the
//! section. libexpat 2.11.0 resumed it as part of the document instead.
//!
//! Uses only the public API; the documents are libexpat master's tests
//! `test_misc_cdata_entity_suspend_wellformed` and `_malformed`.

use expat::{ErrorCode, Events, Handler, Parser, Stopper};

/// Collects character data and suspends after each piece with a `Z`.
struct Suspender(Stopper, Vec<u8>);

impl Handler for Suspender {
    const EVENTS: Events = Events::NONE.character_data(true);

    fn character_data(&mut self, data: &[u8]) {
        self.1.extend_from_slice(data);
        if data.contains(&b'Z') {
            let _ = self.0.stop(true);
        }
    }
}

fn run(doc: &[u8]) -> (Result<(), ErrorCode>, Vec<u8>) {
    let mut p = Parser::new([5; 16]);
    let mut h = Suspender(p.stopper(), Vec::new());
    let mut res = p.parse_with(&mut h, doc, true);
    for _ in 0..100 {
        if res.is_err() || !p.is_suspended() {
            break;
        }
        res = p.resume_with(&mut h);
    }
    assert!(!p.is_suspended(), "no progress");
    (res.map_err(|e| e.code()), h.1)
}

#[test]
fn suspension_in_entity_cdata_resumes_in_the_section() {
    let (res, text) = run(b"<!DOCTYPE doc [\n  <!ENTITY ge 'a<![CDATA[bZ]]>c<![CDATA[d]]>e<![CDATA[fZ]]>g'>\n]>\n<doc>&ge;</doc>\n");
    assert_eq!(res, Ok(()));
    assert_eq!(text, b"abZcdefZg");
}

#[test]
fn unclosed_entity_cdata_after_suspension_is_an_error() {
    let (res, text) = run(b"<!DOCTYPE doc [\n  <!ENTITY ge 'a<![CDATA[bZ'>\n]>\n<doc>&ge;</doc>\n");
    assert_eq!(res, Err(ErrorCode::UnclosedCdataSection));
    assert_eq!(text, b"abZ");
}

#[test]
fn nested_entities_and_document_cdata() {
    let (res, text) = run(
        b"<!DOCTYPE doc [<!ENTITY in '<![CDATA[xZy]]>'><!ENTITY ge 'a&in;b<![CDATA[cZ]]>d'>]><doc>&ge;<![CDATA[eZf]]></doc>",
    );
    assert_eq!(res, Ok(()));
    assert_eq!(text, b"axZybcZdeZf");
}
