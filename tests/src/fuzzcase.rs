//! The per-input checks of the whole-parser fuzz targets and their
//! deterministic seed generator.
//!
//! The fuzz targets (`fuzz/fuzz_targets/parse_trace.rs`,
//! `fuzz/fuzz_targets/buffer_diff.rs`) panic when a check returns an error;
//! `tests/tests/fuzz_corpus.rs` replays the committed corpora
//! (`fuzz/corpus/<target>/`) through the same checks on every CI platform.
//! [`seeds`] produces the seed inputs the corpora are regenerated from
//! (`docs/FUZZING.md`); it is a pure function of a fixed seed.

use crate::docgen::{
    Rng, document, dtd_document, entity_document, external_case, join_external_input,
};
use crate::port::port_trace;
use crate::trace::{first_difference, is_well_formed_trace, mask_q4};
use crate::vectors::upstream;
use expat_oracle::BufferOp;

/// The `parse_trace` check: the first two bytes select the options
/// ([`crate::options_from_selectors`]), the rest is the document. A
/// document containing [`crate::docgen::EXTERNAL_MARKER`] is split into the
/// document and the bodies of its external entities, which the test
/// handler then reads (`ExtHandler::Read`, module 11d;
/// [`crate::docgen::split_external_input`]). The C trace must be well
/// formed and equal to the port's trace; then the allocation-tracker
/// relation must hold exactly ([`crate::tracker::check_from`]: equal
/// counts, and two more runs with tight tracker limits whose traces and
/// tracker events must be equal from creation through `XML_ParserFree`).
/// Inputs shorter than two bytes pass.
pub fn parse_trace_case(data: &[u8]) -> Result<(), String> {
    let [sel, sel2, doc @ ..] = data else {
        return Ok(());
    };
    let mut opts = crate::options_from_selectors(*sel, *sel2);
    let doc = match crate::docgen::split_external_input(doc) {
        Some((d, entities)) => {
            opts.ext_handler = expat_oracle::ExtHandler::Read;
            opts.ext_entities = entities;
            d
        }
        None => doc,
    };
    let c = expat_oracle::parse_trace(doc, &opts).map_err(|e| format!("oracle shim: {e:?}"))?;
    let c_tracker = expat_oracle::last_tracker_bytes();
    if !is_well_formed_trace(&c) {
        return Err("malformed C trace".into());
    }
    let port = port_trace(doc, &opts);
    let port_tracker = crate::port::last_port_tracker();
    let (cm, rust) = mask_q4(&c, &port);
    if let Some((line, l, r)) = first_difference(&cm, &rust) {
        return Err(format!(
            "trace mismatch at line {line}: C `{l}` port `{r}` ({opts:?})"
        ));
    }
    // The allocation tracker relation (module 11c, exact since D-034:
    // equal counts, and equal traces and tracker events with tight
    // limits; the port refusing where C accepts is a failure).
    let base = crate::tracker::Run {
        c,
        port,
        c_tracker,
        port_tracker,
    };
    crate::tracker::check_from(doc, &opts, &base, &mut crate::tracker::Tally::default())
}

/// Decodes a `buffer_diff` input: one flag byte (bit 0 namespaces, bit 1
/// reparse deferral off, bits 4-7 the number of operations minus one), 4
/// bytes per operation (kind and `isFinal`, `n` as 16-bit little endian,
/// request slack), then the document. `None` when the input is too short.
pub fn decode_buffer_input(data: &[u8]) -> Option<(Vec<BufferOp>, bool, bool, &[u8])> {
    let (&flags, rest) = data.split_first()?;
    let nops = usize::from(flags >> 4) + 1;
    if rest.len() < 4 * nops {
        return None;
    }
    let (op_bytes, doc) = rest.split_at(4 * nops);
    let ops = op_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| {
            let is_final = b[0] & 1 != 0;
            let n = i32::from(u16::from_le_bytes([b[1], b[2]]));
            if b[0] & 2 == 0 {
                BufferOp::Parse { n, is_final }
            } else {
                // Keep n <= req so no unwritten byte is parsed, or make the
                // request fail without allocating (-1). A request near
                // INT_MAX failed before libexpat 2.11.0 and allocates
                // since, so the largest request is a few megabytes.
                let req = match b[3] {
                    255 => (1 << 22) - i32::from(b[0] >> 2),
                    254 => -1,
                    s => n + i32::from(s) * 12,
                };
                BufferOp::Buffer { req, n, is_final }
            }
        })
        .collect();
    Some((ops, flags & 1 != 0, flags & 2 == 0, doc))
}

/// The `buffer_diff` check: after every operation the buffer state of C
/// and of the port must be equal. Inputs too short to decode pass.
pub fn buffer_diff_case(data: &[u8]) -> Result<(), String> {
    let Some((ops, ns, deferral, doc)) = decode_buffer_input(data) else {
        return Ok(());
    };
    let c = expat_oracle::buffer_run(doc, &ops, ns, deferral);
    let r = crate::port::buffer_run(doc, &ops, ns, deferral);
    if r != c {
        return Err(format!(
            "port and C differ for {ops:?}:\nport:\n{r}\nC:\n{c}"
        ));
    }
    Ok(())
}

/// Fixed seed of [`seeds`]; changing it changes every seed input.
pub const SEED: u64 = 0x7365_6564_732d_3130;

/// Selector pairs every upstream vector is paired with in the
/// `parse_trace` seeds: default, 1-byte chunks, 3-byte chunks with `|`
/// namespaces, UTF-16 override, ISO-8859-1 override with 2-byte chunks,
/// buffer API without reparse deferral, parameter entity parsing always,
/// namespaces with triplets.
const VECTOR_SELECTORS: [[u8; 2]; 8] = [
    [0x00, 0x00],
    [0x01, 0x00],
    [0x06, 0x00],
    [0x10, 0x00],
    [0x2B, 0x00],
    [0x01, 0x03],
    [0x80, 0x00],
    [0x04, 0x40],
];

/// The seed inputs of a fuzz target (`parse_trace` or `buffer_diff`), in a
/// fixed order; `None` for a target without generated seeds.
///
/// `parse_trace`: every upstream vector under each of
/// `VECTOR_SELECTORS`, then 2,000 generated documents ([`document`]) with
/// random selector pairs, then 2,000 documents with a document type
/// declaration ([`dtd_document`]), then 1,500 entity documents
/// ([`entity_document`]), then 500 entity documents with small
/// billion-laughs limits (second selector with bit 7 set). `buffer_diff`: every upstream vector, 2,000
/// generated documents, 1,000 documents with a DTD and 500 entity
/// documents, each with a
/// random operation header of 1-16 operations whose sizes cover the
/// document.
pub fn seeds(target: &str) -> Option<Vec<Vec<u8>>> {
    let mut r = Rng::new(SEED);
    let vectors: Vec<Vec<u8>> = upstream().iter().map(|v| v.doc()).collect();
    match target {
        "parse_trace" => {
            let mut out = Vec::new();
            for doc in &vectors {
                for sel in VECTOR_SELECTORS {
                    let mut input = sel.to_vec();
                    input.extend_from_slice(doc);
                    out.push(input);
                }
            }
            for _ in 0..2000 {
                let doc = document(&mut r);
                let mut input = vec![r.next_u64() as u8, r.next_u64() as u8];
                input.extend_from_slice(&doc);
                out.push(input);
            }
            // Module 11: documents with a document type declaration.
            for _ in 0..2000 {
                let doc = dtd_document(&mut r);
                let mut input = vec![r.next_u64() as u8, r.next_u64() as u8];
                input.extend_from_slice(&doc);
                out.push(input);
            }
            // Module 11b: documents built around internal entities.
            for _ in 0..1500 {
                let doc = entity_document(&mut r);
                let mut input = vec![r.next_u64() as u8, r.next_u64() as u8];
                input.extend_from_slice(&doc);
                out.push(input);
            }
            // Module 11 billion-laughs limits: entity documents with small
            // limits (second selector bit 7, `options_from_selectors`).
            for _ in 0..500 {
                let doc = entity_document(&mut r);
                let mut input = vec![r.next_u64() as u8, r.next_u64() as u8 | 0x80];
                input.extend_from_slice(&doc);
                out.push(input);
            }
            // Module 11d: documents with external entities whose bodies
            // follow the document (`docgen::join_external_input`), mostly
            // with parameter entity parsing on, the last 300 with small
            // billion-laughs limits.
            for i in 0..1800 {
                let (doc, entities) = external_case(&mut r);
                let pep = [0u8, 1, 2, 2][r.below(4)] << 6;
                let sel = (r.next_u64() as u8 & 0b111) | pep;
                let sel2 = if i < 1500 {
                    r.next_u64() as u8 & 0x7F
                } else {
                    r.next_u64() as u8 | 0x80
                };
                let bodies: Vec<Vec<u8>> = entities.into_iter().map(|(_, b)| b).collect();
                let mut input = vec![sel, sel2];
                input.extend_from_slice(&join_external_input(&doc, &bodies));
                out.push(input);
            }
            Some(out)
        }
        "buffer_diff" => {
            let mut out = Vec::new();
            let generated: Vec<Vec<u8>> = (0..2000).map(|_| document(&mut r)).collect();
            for doc in vectors.iter().chain(&generated) {
                out.push(buffer_seed(&mut r, doc));
            }
            // Module 11: documents with a document type declaration.
            for _ in 0..1000 {
                let doc = dtd_document(&mut r);
                out.push(buffer_seed(&mut r, &doc));
            }
            // Module 11b: documents built around internal entities.
            for _ in 0..500 {
                let doc = entity_document(&mut r);
                out.push(buffer_seed(&mut r, &doc));
            }
            Some(out)
        }
        _ => None,
    }
}

/// A `buffer_diff` input for `doc`: random flags and operations that feed
/// the document in pieces, the last one final.
fn buffer_seed(r: &mut Rng, doc: &[u8]) -> Vec<u8> {
    let nops = 1 + r.below(16);
    let flags = ((nops - 1) as u8) << 4 | (r.next_u64() as u8 & 0b11);
    let mut input = vec![flags];
    let mut left = doc.len();
    for i in 0..nops {
        let last = i + 1 == nops;
        let n = if last {
            left
        } else {
            r.below(left.min(64) + 1)
        };
        left -= n;
        let n = u16::try_from(n).unwrap_or(u16::MAX);
        let buffer = r.one_in(2);
        let kind = u8::from(last) | if buffer { 2 } else { 0 };
        let slack = if r.one_in(20) {
            *r.pick(&[254u8, 255])
        } else {
            r.below(4) as u8
        };
        let [lo, hi] = n.to_le_bytes();
        input.extend_from_slice(&[kind, lo, hi, slack]);
    }
    input.extend_from_slice(doc);
    input
}
