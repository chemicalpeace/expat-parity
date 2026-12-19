//! Attribute defaulting reads only the declarations with a default value
//! (D-076, CVE-2026-141595, libexpat PR #1535). These tests check that
//! the defaults applied, their order and the specified count stay as
//! before, also in an external entity parser, which copies the DTD.
//!
//! Uses only the public API.

use expat::{Events, ExternalEntities, Handler, Parser};

const SALT: [u8; 16] = [3; 16];

/// Each start tag's attributes and specified count; parses the external
/// general entity `e.xml` as `<e/>`.
#[derive(Default)]
struct Log(Vec<Start>);

/// A start tag: name, attributes, specified count.
type Start = (Vec<u8>, Vec<(Vec<u8>, Vec<u8>)>, usize);

impl Handler for Log {
    const EVENTS: Events = Events::NONE.start_element(true).external_entity_ref(true);

    fn start_element(&mut self, name: &[u8], atts: &[(&[u8], &[u8])], specified: usize) {
        let atts = atts.iter().map(|(n, v)| (n.to_vec(), v.to_vec())).collect();
        self.0.push((name.to_vec(), atts, specified));
    }

    fn external_entity_ref(
        &mut self,
        entities: &mut ExternalEntities<'_>,
        context: Option<&[u8]>,
        _base: Option<&[u8]>,
        _system_id: Option<&[u8]>,
        _public_id: Option<&[u8]>,
    ) -> bool {
        let Some(mut child) = entities.create(context, None) else {
            return false;
        };
        child.parse_with(self, b"<e/>", true).is_ok()
    }
}

fn pairs(list: &[(&str, &str)]) -> Vec<(Vec<u8>, Vec<u8>)> {
    list.iter()
        .map(|(n, v)| (n.as_bytes().to_vec(), v.as_bytes().to_vec()))
        .collect()
}

#[test]
fn only_valued_declarations_are_applied_in_declaration_order() {
    let doc = b"<!DOCTYPE r [
        <!ENTITY x SYSTEM 'e.xml'>
        <!ATTLIST e i1 CDATA #IMPLIED d1 CDATA 'one' r1 CDATA #REQUIRED
                    f1 CDATA #FIXED 'two' i2 CDATA #IMPLIED d2 CDATA 'three'>
        <!ATTLIST e d1 CDATA 'ignored' d3 CDATA 'four'>
    ]><r><e/><e d2='own' i1='x'/>&x;</r>";
    let mut log = Log::default();
    assert_eq!(Parser::new(SALT).parse_with(&mut log, doc, true), Ok(()));
    let defaults = pairs(&[
        ("d1", "one"),
        ("f1", "two"),
        ("d2", "three"),
        ("d3", "four"),
    ]);
    assert_eq!(
        log.0,
        [
            (b"r".to_vec(), vec![], 0),
            (b"e".to_vec(), defaults.clone(), 0),
            (
                b"e".to_vec(),
                pairs(&[
                    ("d2", "own"),
                    ("i1", "x"),
                    ("d1", "one"),
                    ("f1", "two"),
                    ("d3", "four")
                ]),
                2
            ),
            // The external entity parser's copy of the DTD.
            (b"e".to_vec(), defaults, 0),
        ]
    );
}
