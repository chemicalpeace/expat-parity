# Roadmap

Status of the port against the points listed by the libexpat maintainer in
"What a rewrite of libexpat needs" (Sebastian Pipping, 2026-11-10,
<https://blog.hartwork.org/posts/what-a-libexpat-rewrite-needs/>), and the
work planned for each. The reference is libexpat 2.11.0. Figures are from
the decisions cited; `docs/STATE.md` has the current state and
`docs/REPORT.md` the evidence.

Status words: **done** (implemented and compared with libexpat),
**partial** (some of it done, the rest listed), **open** (not started).

| # | Point | Status |
|---|-------|--------|
| 1 | Drop-in C header and shared library, all public functions working | done on Linux |
| 2 | Graceful handling of out-of-memory situations | done while parsing |
| 3 | Protection against billion laughs, parameter laughs and quadratic runtime, without rejecting benign documents | done, as libexpat |
| 4 | External entities available, disabled by default | done, as libexpat |
| 5 | Security beyond memory safety | partial |
| 6 | XML 1.0 fifth edition rather than fourth edition or 1.1 | option for names |
| 7 | Full support for DTD, parameter entities, general entities | done, as libexpat |
| 8 | Testing against the XML specification and libexpat's test suite | done |
| 9 | Parsing speed above libexpat compiled with Fil-C | done (aarch64 and x86_64 Linux) |
| 10 | Continuous bug and feature parity with libexpat | partial |
| 11 | Sharing bugs found in libexpat with upstream | open |
| 12 | Maintaining the rewrite | ongoing |
| 13 | MIT or similar licence | done |

## 1. Drop-in C interface

Done: `crates/expat-capi` exports every function declared in libexpat
2.11.0's `expat.h` (D-047 to D-057, D-069), built as a static and a
shared library. A C trace program built once against libexpat and once against
`expat-capi` gives equal output on the upstream vectors under every
handler set (`scripts/capi-check.sh`, 152,610 runs at D-057 and again
at D-069).

`scripts/build-dropin.sh` builds it as `libexpat.so.1` with libexpat's
headers, and libexpat 2.11.0's own test suite passes against that library
except for 13 tests of libexpat internals (`scripts/runtests-check.sh`,
D-060, D-069). libexpat's `xmlwf`, linked against it, gives libexpat's
expected `run-xmltest` log (`scripts/xmltest-check.sh`, D-072).
`EXPAT_ACCOUNTING_DEBUG` and `EXPAT_ENTITY_DEBUG` give libexpat's lines,
with the port's source locations (`scripts/debug-output-check.sh`, D-074).
`XML_ParserCreate_MM` receives every allocator call libexpat makes.

Remaining:
- Library names and symbol versioning for macOS and Windows.
- After `XML_ParserReset`, keep tags, pools and tables as libexpat does
  (bindings are kept), so allocator calls after a reset match too.
- Known differences are documented: `XML_GetIdAttributeIndex` before the
  first start tag (D-056), converter call counts of unknown encodings
  (D-057).

## 2. Out of memory

Done: every allocation point of the parser is failed in turn and compared
with libexpat through `XML_ParserCreate_MM` (D-058, 83,023 failure points,
equal results).

Done as well: while parsing, the port's collections grow fallibly
(`try_reserve`), so a failure of the system allocator ends the parse with
`XML_ERROR_NO_MEMORY` instead of aborting; a test with a failing global
allocator fails every allocation in turn and checks that the process
does not abort (D-061).

Done as well: creating, configuring and resetting a parser report a
failure of the system allocator (`Parser::try_with_options`; `NULL`,
`XML_STATUS_ERROR` or `XML_FALSE` through the C interface), checked at
each allocation point by the same test (D-065).

Done as well: the reference-count blocks (`Arc`) of the shared control,
the input buffer, an internal entity's text, an unknown encoding and an
application memory suite, and the closures of an unknown encoding, are
preceded by a reservation of the same size that reports the failure;
the memory suite of `XML_ParserCreate_MM` keeps its blocks in fallibly
grown tables (D-067). The same test covers `XML_ParserCreate_MM` and an
unknown encoding.

Remaining: stable Rust has no fallible `Arc` or `Box` constructor, so
memory taken by another thread between the reservation and the
allocation still aborts the process (D-067).

## 3. Amplification and quadratic runtime

Done: libexpat's billion-laughs accounting and allocation tracker are
ported with exact parity (D-034, D-046); parameter entities are counted as
in libexpat. The namespaced-attribute duplicate check was quadratic in an
earlier version of the port and is fixed, with a scaling test against C on
three platforms (REPORT, "Part 2"). Limits and measured peaks:
`docs/DTD-SECURITY.md`.

Done as well: large benign DocBook and DITA documents measured against
the default limits, with the same results in C and in the port
(`scripts/doc-limits.sh`, D-063). The 352 DITA documents of the DITA Open
Toolkit user guide parse with the defaults; the PostgreSQL 17 manual,
assembled from external entities, is refused by the amplification limit
in both (factor about 1,687 against the default of 100).

Remaining: these documents are not in the throughput benchmarks.

## 4. External entities

Done, as libexpat: the library never fetches anything; an external entity
reaches the application's handler only, and parameter entity parsing is
off by default (D-055).

## 5. Security beyond memory safety

Done: the parser crate has `#![forbid(unsafe_code)]`; unsafe code is
limited to the C interface and documented per block. CI runs Miri, fuzz
smoke tests, `cargo deny`, and a check of the vendored C sources. The
CVEs fixed up to libexpat 2.11.0 are checked against the port
(`tests/tests/cve_2_10_0.rs`, `tests/tests/cve_2_11_0.rs`).

Remaining: OSS-Fuzz integration; a security policy for coordinated
disclosure together with libexpat for issues that affect both.

## 6. XML 1.0 fifth edition

Done in libexpat 2.11.0, which the port follows (D-069): names use the
fifth-edition rules, characters outside the Basic Multilingual Plane
included. Before, the port offered them as an option outside the parity
tests (`Parser::set_fifth_edition_names`, D-064), now deprecated.

## 7. DTD and entities

Done, as libexpat (non-validating): internal and external subsets,
parameter and general entities, attribute defaults, the declaration
handlers (D-053).

## 8. Testing against the specification and libexpat's tests

Done: the 540 inputs taken from libexpat's unit tests are compared under many
option sets (`tests/vectors/upstream.jsonl`); the W3C XML Conformance Test
Suite is compared (D-059, 2,586 documents, 12,930 runs, equal); fuzzing
compares both parsers on generated input.

Done as well: libexpat's own test suite against the drop-in library
(D-060, see 1).

## 9. Speed

Done on one aarch64 Linux VM: 1.91x-2.44x the throughput of libexpat
built with Fil-C 0.687 (2026-11-13), and after D-043 to D-046 0.68x-1.24x
of libexpat built with clang `-O2` (median 1.00x). REPORT, "Benchmarks".

Done on x86_64 Linux (GitHub-hosted runner, one run, D-066): 1.61x-3.29x
the throughput of libexpat built with Fil-C 0.687 (median 2.88x) and
0.54x-0.99x of libexpat built with clang `-O2` (median 0.80x), with the
code after D-043 to D-046. The workflow `.github/workflows/bench.yml`
repeats the measurement on demand.

Remaining: the gap to plain C, larger on x86_64 than on aarch64; UTF-16
input, the slowest case.

## 10. Parity over time

Done: the port is pinned to libexpat 2.11.0 (moved from 2.10.0 by
D-069, which followed `docs/RELEASING.md`) and compared with the vendored
copy on every CI run.

Done as well: the procedure for each libexpat release is written down
(`docs/RELEASING.md`), and a weekly job compares the port with libexpat's
development branch (`scripts/upstream-check.sh`, D-062).

Remaining: changes on the development branch after 2.11.0 are ported
with the release that contains them.

## 11. Upstream

Open, not planned at present. `m_idAttIndex` (D-056) and the unknown
encoding over-read (Q-5) are fixed in libexpat 2.11.0. One finding could
be reported to libexpat:
- Undefined behaviour in the accounting of a name cut off by the end of
  the buffer in the epilog (Q-4, D-029, `docs/DIVERGENCES.md`).

## 12. Maintenance

Ongoing. Decisions are recorded in `docs/DECISIONS.md`, divergences in
`docs/DIVERGENCES.md`. Contributors and reviewers are welcome
(`CONTRIBUTING.md`).

## 13. Licence

MIT, as libexpat.

## Order of work

1. The gap to plain C, UTF-16 input first (9).
2. Fifth edition names: option done (D-064); the default follows libexpat (6).
