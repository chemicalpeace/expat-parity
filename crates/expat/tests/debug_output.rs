//! The `EXPAT_ACCOUNTING_DEBUG` and `EXPAT_ENTITY_DEBUG` lines sent to
//! [`Parser::set_debug_output`] (D-074). The expected lines are libexpat
//! 2.11.0's for the same document, with its parser address replaced by the
//! identifier given here and the source locations masked.

// reason: a panic is the assertion mechanism in tests (D-011).
#![allow(clippy::expect_used)]

use std::sync::{Arc, Mutex};

use expat::{DebugOutput, Parser};

fn collect(accounting: u64, entities: u64, doc: &[u8], limit: Option<f32>) -> (Vec<String>, bool) {
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&lines);
    let mut p = Parser::new([7; 16]);
    if let Some(f) = limit {
        assert!(p.set_billion_laughs_maximum_amplification(f));
        p.set_billion_laughs_activation_threshold(0);
    }
    p.set_debug_output(Some(DebugOutput::new(
        accounting,
        entities,
        0x1234,
        Arc::new(move |l: &str| sink.lock().expect("lock").push(l.to_owned())),
    )))
    .expect("output set");
    let ok = p.parse(doc, true).is_ok();
    let got = lines.lock().expect("lock").clone();
    (got, ok)
}

/// Replaces each `(file.rs:N)` and `, file.rs:N)` location with `SRC`.
fn mask(line: &str) -> String {
    let mut out = String::new();
    for (n, word) in line.split(' ').enumerate() {
        if n > 0 {
            out.push(' ');
        }
        let core = word.trim_start_matches('(').trim_end_matches(')');
        let is_location = core
            .split_once(".rs:")
            .is_some_and(|(_, line)| !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()));
        if is_location {
            out.push_str(&word.replace(core, "SRC"));
        } else {
            out.push_str(word);
        }
    }
    out
}

const DOC: &[u8] =
    b"<!DOCTYPE r [<!ENTITY e \"a&#x9;b\"><!ENTITY f \"&e;&e;\">]><r x=\"&e;\">&f;&lt;</r>";

const EXPECTED: &[&str] = &[
    "expat: Accounting(0x1234): Direct          9, indirect          0, amplification     1.00 (+     9 bytes DIR|0, SRC)           \"<!DOCTYPE\"",
    "expat: Accounting(0x1234): Direct         10, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \" \"",
    "expat: Accounting(0x1234): Direct         11, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \"r\"",
    "expat: Accounting(0x1234): Direct         12, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \" \"",
    "expat: Accounting(0x1234): Direct         13, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \"[\"",
    "expat: Accounting(0x1234): Direct         21, indirect          0, amplification     1.00 (+     8 bytes DIR|0, SRC)           \"<!ENTITY\"",
    "expat: Accounting(0x1234): Direct         22, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \" \"",
    "expat: Accounting(0x1234): Direct         23, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \"e\"",
    "expat: Accounting(0x1234): Direct         24, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \" \"",
    "expat: Accounting(0x1234): Direct         33, indirect          0, amplification     1.00 (+     9 bytes DIR|0, SRC)           \"\\\"a&#x9;b\\\"\"",
    "expat: Accounting(0x1234): Direct         34, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \">\"",
    "expat: Accounting(0x1234): Direct         42, indirect          0, amplification     1.00 (+     8 bytes DIR|0, SRC)           \"<!ENTITY\"",
    "expat: Accounting(0x1234): Direct         43, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \" \"",
    "expat: Accounting(0x1234): Direct         44, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \"f\"",
    "expat: Accounting(0x1234): Direct         45, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \" \"",
    "expat: Accounting(0x1234): Direct         53, indirect          0, amplification     1.00 (+     8 bytes DIR|0, SRC)           \"\\\"&e;&e;\\\"\"",
    "expat: Accounting(0x1234): Direct         54, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \">\"",
    "expat: Accounting(0x1234): Direct         55, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \"]\"",
    "expat: Accounting(0x1234): Direct         56, indirect          0, amplification     1.00 (+     1 bytes DIR|0, SRC)           \">\"",
    "expat: Accounting(0x1234): Direct         67, indirect          0, amplification     1.00 (+    11 bytes DIR|0, SRC)           \"<r x=\\\"&e;\\\">\"",
    "expat: Accounting(0x1234): Direct         70, indirect          0, amplification     1.00 (+     3 bytes DIR|0, SRC)           \"&e;\"",
    "expat: Entities(0x1234): Count         0, depth  1/ 1 &e; START scanned 0/3, expanded 0? (SRC)",
    "expat: Entities(0x1234): Count         0, depth  1/ 1 &e; STOP  scanned 3/3, expanded 3! (SRC)",
    "expat: Entities(0x1234): Count         1, depth  1/ 1 &e; OPEN  scanned 3/3, expanded 3! (SRC)",
    "expat: Accounting(0x1234): Direct         70, indirect          1, amplification     1.01 (+     1 bytes EXP|0, SRC)           \"a\"",
    "expat: Accounting(0x1234): Direct         70, indirect          2, amplification     1.03 (+     1 bytes EXP|0, SRC)           \"\\t\"",
    "expat: Accounting(0x1234): Direct         70, indirect          3, amplification     1.04 (+     1 bytes EXP|0, SRC)           \"b\"",
    "expat: Entities(0x1234): Count         1, depth  1/ 1 &e; CLOSE scanned 3/3, expanded 3! (SRC)",
    "expat: Accounting(0x1234): Direct         73, indirect          3, amplification     1.04 (+     3 bytes DIR|0, SRC)           \"&f;\"",
    "expat: Entities(0x1234): Count         1, depth  1/ 1 &f; START scanned 0/6, expanded 0? (SRC)",
    "expat: Entities(0x1234): Count         1, depth  1/ 1 &f; STOP  scanned 6/6, expanded 12! (SRC)",
    "expat: Entities(0x1234): Count         2, depth  1/ 1 &f; OPEN  scanned 6/6, expanded 12! (SRC)",
    "expat: Accounting(0x1234): Direct         73, indirect          6, amplification     1.08 (+     3 bytes EXP|0, SRC)           \"&e;\"",
    "expat: Entities(0x1234): Count         3, depth  2/ 2   &e; OPEN  scanned 3/3, expanded 3! (SRC)",
    "expat: Accounting(0x1234): Direct         73, indirect          9, amplification     1.12 (+     3 bytes EXP|0, SRC)           \"a\\tb\"",
    "expat: Entities(0x1234): Count         3, depth  2/ 2   &e; CLOSE scanned 3/3, expanded 3! (SRC)",
    "expat: Accounting(0x1234): Direct         73, indirect         12, amplification     1.16 (+     3 bytes EXP|0, SRC)           \"&e;\"",
    "expat: Entities(0x1234): Count         4, depth  2/ 2   &e; OPEN  scanned 3/3, expanded 3! (SRC)",
    "expat: Accounting(0x1234): Direct         73, indirect         15, amplification     1.21 (+     3 bytes EXP|0, SRC)           \"a\\tb\"",
    "expat: Entities(0x1234): Count         4, depth  2/ 2   &e; CLOSE scanned 3/3, expanded 3! (SRC)",
    "expat: Entities(0x1234): Count         4, depth  1/ 2 &f; CLOSE scanned 6/6, expanded 12! (SRC)",
    "expat: Accounting(0x1234): Direct         77, indirect         15, amplification     1.19 (+     4 bytes DIR|0, SRC)           \"&lt;\"",
    "expat: Accounting(0x1234): Direct         77, indirect         16, amplification     1.21 (+     1 bytes EXP|0, SRC)           \"<\"",
    "expat: Accounting(0x1234): Direct         81, indirect         16, amplification     1.20 (+     4 bytes DIR|0, SRC)           \"</r>\"",
];

#[test]
fn lines_match_libexpat() {
    let (got, ok) = collect(2, 1, DOC, None);
    assert!(ok);
    assert!(got.iter().all(|l| l.ends_with('\n')));
    let got: Vec<String> = got.iter().map(|l| mask(l.trim_end_matches('\n'))).collect();
    assert_eq!(got, EXPECTED);
}

#[test]
fn source_locations_name_the_port() {
    let (got, _) = collect(2, 1, DOC, None);
    assert!(
        got.iter()
            .all(|l| (l.contains("parse/") || l.contains("parse\\")) && l.contains(".rs:"))
    );
}

#[test]
fn levels_select_the_output() {
    assert!(collect(0, 0, DOC, None).0.is_empty());
    // Level 1 accounting reports refusals only.
    assert!(collect(1, 0, DOC, None).0.is_empty());
    let entities = collect(0, 1, DOC, None).0;
    assert!(!entities.is_empty());
    assert!(
        entities
            .iter()
            .all(|l| l.starts_with("expat: Entities(0x1234): "))
    );
    // Level 3 shows long tokens in full, level 2 shortens them.
    let doc = b"<r>aaaaaaaaaabbbbbbbbbbccccccccccdddddddddd</r>";
    let two = collect(2, 0, doc, None).0;
    let three = collect(3, 0, doc, None).0;
    assert!(
        two.iter()
            .any(|l| l.ends_with("\"aaaaaaaaaa[..]dddddddddd\"\n"))
    );
    assert!(
        three
            .iter()
            .any(|l| l.ends_with("\"aaaaaaaaaabbbbbbbbbbccccccccccdddddddddd\"\n"))
    );
}

#[test]
fn refusal_is_reported() {
    let (got, ok) = collect(1, 0, DOC, Some(1.0));
    assert!(!ok);
    assert_eq!(got.len(), 1);
    let line = got.first().map_or("", String::as_str);
    assert!(line.starts_with("expat: Accounting(0x1234): Direct "));
    assert!(line.ends_with(")\n"));
    assert!(mask(line.trim_end_matches('\n')).ends_with(" ABORTING (SRC)"));
}

#[test]
fn turned_off() {
    let calls = Arc::new(Mutex::new(0usize));
    let sink = Arc::clone(&calls);
    let mut p = Parser::new([7; 16]);
    p.set_debug_output(Some(DebugOutput::new(
        3,
        2,
        1,
        Arc::new(move |_: &str| {
            let mut n = sink.lock().expect("lock");
            *n = n.saturating_add(1);
        }),
    )))
    .expect("output set");
    p.set_debug_output(None).expect("output removed");
    assert!(p.parse(DOC, true).is_ok());
    assert_eq!(*calls.lock().expect("lock"), 0);
}
