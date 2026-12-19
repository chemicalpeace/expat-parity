# State

Single source of truth for resuming work. Update in the same commit as any
state change. Read with `docs/DECISIONS.md` and `git log`.

## Snapshot

- **Target:** libexpat 2.11.0 (`R_2_11_0`, `bbdb35e85b68284cb20ad8876c56e9b80175babb`) — frozen (D-001; moved from 2.9.0 by D-042 on 2026-11-13 and from 2.10.0 by D-069 on 2026-12-13).
- **External entity parsers outside a handler (D-070):** several can be
  created, as in libexpat; each takes its parent's state at its first
  use.
- **2.11.0 parity (branch `libexpat-2.11.0`, D-069):** oracle re-vendored
  at 2.11.0; the port follows CVE-2026-124317 (closes Q-5) and
  CVE-2026-134703, the Fifth Edition names, the `size_t` migration, the
  in-place first `XML_Parse` call and the event pointer changes, the
  64-bit buffer functions and the other observable changes D-069 lists.
  Release workspace tests (debug and release), `capi-check.sh` (152,610
  runs equal), `w3c-check.sh` (12,930 runs, 0 mismatches) and
  `runtests-check.sh` (libexpat 2.11.0's suite: 5457 of 5556 runs pass,
  the rest are the 13 white-box tests) pass on aarch64 Linux; macOS and
  Windows CI, Miri and the fuzz smoke tests run on the pull request.
- **Throughput measurement:** harness in `benches/filc/`. On one aarch64
  Linux VM, before D-043, port throughput was 1.91x-2.44x that of C
  libexpat 2.10.0 built with Fil-C 0.687 and 0.50x-0.83x that of C built
  with clang `-O2`. After D-043 to D-046 the last run measured 0.68x-1.24x
  of C clang `-O2` (median 1.00x; UTF-16 input slowest); Fil-C was not
  measured again. On a GitHub-hosted x86_64 Linux runner (D-066, one
  run) the port reached 1.61x-3.29x of C built with Fil-C and 0.54x-0.99x
  of C clang `-O2` (REPORT.md "Benchmarks").
- **Phase:** 3 (bottom-up port). Phases 0, 1, 2 complete; Phase 3 modules 1-10 done;
  module 11 in progress: 11a (declarations, PR #6), 11b (internal entity
  expansion and recursion, PR #7), 11b2 (billion-laughs limits, PR #8) and
  11c (allocation tracker, D-030) done; 11d step D1 (external entity and
  not-standalone test handlers, D-031) and step D2 (external entity
  parsers, D-032) done. `Stop::DtdNotPorted` is removed: every document
  parses to C's result. Step E (DTD coverage) and the module 11 summary
  table with its remaining gaps are recorded. Coverage is measured in CI
  on all three platforms with the full suite (PR #13, REPORT.md "Coverage
  on every CI platform"): `crates/expat` 94.95 % lines / 95.16 % regions /
  92.27 % functions on Linux and macOS, 94.93 % / 95.13 % / 92.27 % on
  Windows, after correcting an llvm-cov artefact that had hidden 7 covered
  lines (raw step E figure 94.86 %). DV-1 (tracker refusing earlier than
  C) is removed by exact per-allocation parity (D-034 stages 1-8, PR #16):
  equal tracker streams, traces, W1/W2/R1 boundaries and structure sizes
  on aarch64 Linux, x86_64 Linux, aarch64 macOS and x86_64 Windows, CI run
  38245716778; REPORT.md "DV-1 parity, stages 2-8". Q-5 fixed (PR #15, D-035). Part 2 of the
  coverage work (PR #18): unparsed-entity handler, external entity bodies
  incl. `entityValueProcessor`, `m_nsAtts` growth vs C; quadratic
  namespaced duplicate check fixed; its C-relative scaling test passed on
  all three CI runners (CI run 38289234285). The encoding argument of
  external entity parsers is compared (PR #19, no difference). The
  coverage figures above are PR #13's tree (7,552 lines); see "Next steps"
  5 for the latest recorded ones (not the current tree's). Allocation failure injection per allocation
  point: D-058. Module 12 slice 1 (public `expat::Parser` without
  callbacks, D-038) is merged (PR #22, merge commit 3fe249be); slice 2
  (error texts, `Display`, `std::error::Error`, D-039) is merged (PR #23,
  merge commit 64d3fca7); slice 3 (encoding name and namespace separator
  options, D-040) is merged (PR #24, merge commit 606a7d89). S4 (the
  callback MVP) is merged in two PRs: the oracle handler mask (PR #25,
  merge commit 70038a4e) and the public callback API `Handler`, `Events`,
  `Parser::parse_with` (D-041, PR #26, merge commit 2b75ecc9). The `Sink`
  and in-callback position (D-037) are deferred past the MVP.
- **Remote:** `chemicalpeace/expat-parity`, public (renamed from
  `chemicalpeace/expat-rs` on 2026-10-14, D-036; the old URL redirects).
  Changes land through short-lived
  branches and pull requests merged only on green CI (D-013).
- **CI:** GitHub Actions, jobs: check (fmt, clippy, debt, vendor, generated
  tables, doc, deny), test on ubuntu-latest / macos-latest / windows-latest,
  Miri, fuzz smoke (60 s per target), coverage on ubuntu-latest /
  macos-latest / windows-latest (`scripts/coverage.sh`, artifacts
  `coverage-<OS>`). Green on PR #1 (modules 1-5), PR #2
  (modules 6-7), PR #3 (module 8), PR #4 (module 9), PR #5 (module 10),
  PR #6 (module 11a), PR #7 (module 11b), PR #8 (module 11b2), PR #9
  (module 11c), PR #10 (module 11d D1) and the module 11d D2 PR before
  merge; see the PRs for the runs. Windows needed two
  fixes in PR #1 (D-016, `.gitattributes`).

## Blockers

None. The unknown-encoding `XmlParseXmlDecl` position finding (Q-5) that
made `init_diff::xml_decl_in_every_builtin_encoding` fail intermittently
is fixed and merged (PR #15, main a990a8c, D-035); post-merge main CI
38240812899 green on every job.

## Module Definition of Done

A Phase 3 module is done when all of these hold, in the same PR:

1. Differential tests against the C oracle are green (exhaustive where the
   domain allows, otherwise structured + random inputs), and a deliberately
   injected bug is shown to be caught.
2. Every touched entry point has been fuzzed differentially for >= 10 minutes
   with no finding; executions recorded in `docs/REPORT.md`; the minimised
   corpus is committed.
3. Module docs (rustdoc with an example), `docs/ARCHITECTURE.md` module map,
   decisions in `docs/DECISIONS.md`, divergences in `docs/DIVERGENCES.md`.
4. This file updated. CI green on the PR.

## Environment notes (for a fresh machine)

- Needs a C compiler (`build-essential` or Xcode CLT), rustup. Toolchain is
  pinned by `rust-toolchain.toml` (1.99.0); nightly for Miri/fuzz.
- `cargo install cargo-fuzz --locked` and `cargo-deny` (prebuilt release
  binaries work).
- Builds are faster with `CARGO_TARGET_DIR` on local disk.

## Phase checklist

- [x] Phase 0 — selection, scoring table, freeze (D-001)
- [x] Phase 1 — workspace, vendored oracle (+ `scripts/verify-vendor.sh`), docs, debt check, CI workflow, deny
- [x] Phase 2 — oracle FFI + trace shim; trace spec (ARCHITECTURE.md); 540 upstream vectors with provenance + golden traces; differential harness (`tests/src/diff.rs`); harness self-test (permanent mutation tests + deliberate-bug demonstration, REPORT.md); fuzz target `parse_trace`
- [ ] Phase 3 — bottom-up port (module table below)
- [ ] Phase 4–5 — long fuzzing, coverage ≥95 %, sanitizers, benchmarks, release gates

## Phase 3 modules (bottom-up order, D-004)

| # | Module | C source | Status |
|---|---|---|---|
| 1 | `chartab` byte-type tables | `asciitab.h` `iasciitab.h` `latin1tab.h` `utf8tab.h`, `xmltok_impl.h` | **done** — all 10 tables x 256 bytes equal to C; generated by `scripts/gen_tables.py` (CI checks it is current) |
| 2 | `naming` name-char predicates + UTF-8 validity | `nametab.h`, `xmltok.c` L86-L195 | **done** — all 65,536 BMP units; all 2-byte and lead3 3-byte sequences exhaustive vs C |
| 3 | `encode` UTF-8/UTF-16 encoders | `xmltok.c` `XmlUtf8Encode` `XmlUtf16Encode` | **done** — every value 0..=0x110010 and i32 max vs C |
| 4 | `siphash` | `siphash.h` | **done** — C self-test, all lengths 0..=80 x update splits 0..=17, 20k random cases vs C |
| 5 | `tok` scanner template, single-byte encodings | `xmltok_impl.c`; normal encodings of `xmltok.c` | **done** — see ARCHITECTURE "Tokenizer"; D-014, D-015 |
| 6 | `tok` UTF-16LE/BE + unknown encodings, conversions (`toUtf8`/`toUtf16`) | `xmltok.c` | **done** — `Utf16`, `Unknown<C>`, `tok::convert`; D-017, D-018 |
| 7 | `tok` XML decl + encoding detection (`initScan`, Q-3) | `xmltok.c`, `xmltok_ns.c` | **done** — `tok::init`, `tok::xmldecl`; D-019; Q-3 resolved (replicate) |
| 8 | `role` prolog state machine | `xmlrole.c` | **done** — `role::PrologState`, all 51 handlers; D-020 |
| 9 | `pool` / `hash` / `heap`: string pool, hash table, allocation accounting | `xmlparse.c` | **done** — `StringPool`, `HashTable`, `Heap`; white-box vs C (block lists, slot layout, every allocation request, failure of each attempt); D-021 |
| 10 | `parse` parser state, buffer (`XML_Parse`, `XML_GetBuffer`, `XML_ParseBuffer`, reparse deferral), prolog without DTD, content, attributes, namespaces, CDATA, epilog (Q-1, Q-2) | `xmlparse.c` | **done** — `parse::Parser`; whole parses equal to C by trace (upstream vectors under 11 option sets incl. namespace triplets, generated documents, fuzzing), buffer state white-box; D-023, D-025; Q-1/Q-2 resolved (replicate, D-024). DTD roles stopped with `Stop::DtdNotPorted` until module 11 |
| 11 | `parse` DTD, entities, amplification limits | `xmlparse.c` | **11a done** — declarations (`parse::decl`, `parse::model`, entity tables); spec `docs/DTD-SECURITY.md`, D-026, D-027. **11b done** — internal entity expansion in content, attribute values, default values, parameter entities and entity values, recursion and nesting checks (`parse::entity`, D-028); 540/540 upstream vectors compared. **11b2 done** — billion-laughs setters, bounded amplification tests, Q-4 (D-029). **11c done** — allocation tracker charged at C's allocation points, never below C (`parse::tracker`, D-030, divergence DV-1). **11d D1 done** — external entity and not-standalone handler call sites, `getContext`, foreign DTD (D-031). **11d D2 done** — external entity parsers (`parse::external`: text declarations, conditional sections, PEs in entity values, shared DTD/tracker/accounting, D-032); `Stop::DtdNotPorted` removed. Coverage and summary: REPORT.md (module 11 step E, module 11 summary); DV-1 removed by exact tracker parity (D-034 stages 1-8; R1 found and fixed) |
| 12 | public API `expat::Parser` (default handler, `XML_StopParser`/`XML_ResumeParser`, external entity parsers, unknown-encoding handler, `XML_GetInputContext`, entropy for the salt) | — | **slice 1 done** (D-038, PR #22): `Parser::new(salt)`, `Parser::parse` (`XML_Parse`, default encoding, no namespaces, no callbacks), `Error` with `ErrorCode` and position; compared with the C oracle call by call in `public_api_diff.rs` (T2: 540 upstream vectors and 600 generated documents in one call, byte by byte and in random pieces; T3: calls after the end, after an error and after deferral, random sequences): result and error code of every call, line, column and byte index of every failed call, tested with `internal-api` off in `crates/expat/tests/public_api.rs`. **slice 2 done** (D-039, PR #23): `ErrorCode::description` (the vendored `XML_ErrorString` texts, compared with C), `Display` for `ErrorCode` and `Error`, `std::error::Error` for `Error` with `std`. **slice 3 done** (D-040, PR #24): `Parser::with_options(salt, Options)`, `Options` (`#[non_exhaustive]`, builder: raw encoding name kept up to its first NUL, namespace separator `Option<u8>` with `0` valid); compared with C for 17 encoding names and 12 separators plus none. **S4 MVP done** (D-041; PR #25 oracle handler mask, PR #26 public API): `Handler` (nine events: start/end element, character data, processing instruction, comment, CDATA start/end, namespace declaration start/end; `&[u8]` data), `Events` (`ALL`, `NONE`, default `Handler::EVENTS = Events::ALL`), `Parser::parse_with` (handler given to each call; `parse` is `parse_with` with `Events::NONE`); compared with C by trace under the handler mask on T2 and the S3 encoding and separator matrix (separator NUL included). In-callback position, context, `Sink` (D-037), stop/resume and the rest of the list are not started |
| 13 | `expat-capi` (optional) | `expat.h` | **slice 1 done** (D-047): creation and release, user data, the nine handlers of `Events`, `XML_Parse`, error code and text, position between calls, version; **event positions inside handlers** (D-048); `XML_GetBuffer` and `XML_ParseBuffer` (D-049); `XML_StopParser` and `XML_ResumeParser` (D-050); `XML_SetDefaultHandler` and `XML_SetDefaultHandlerExpand` (D-051); `XML_DefaultCurrent` (D-052); the declaration handlers, `XML_FreeContentModel`, `XML_SetBase` and `XML_GetBase` (D-053); the parser settings, properties, `XML_ParserReset`, `XML_ParserCreate_MM`, `XML_GetParsingStatus`, the memory functions and `XML_GetFeatureList` (D-054); external entities and `XML_SetNotStandaloneHandler` (D-055); `XML_GetCurrentByteCount`, `XML_GetIdAttributeIndex` and `XML_GetInputContext` with their 64-bit forms (D-056); `XML_SetUnknownEncodingHandler` (D-057); output equal to libexpat for a C program built against both (`scripts/capi-check.sh`: 541 documents x 282 runs and 48 runs on six documents with external entities, plus the error cases of the buffer and stop functions). Every function of `expat.h` is exported |

Fuzz targets: `parse_trace` (differential since module 10: port vs C by
trace, including DTDs and, since module 11d, external entity bodies read
through external entity parsers; also checks the allocation-tracker
relation), `buffer_diff` (module 10: buffer state after every input call,
white-box). Every target's corpus is committed and versioned
(`docs/FUZZING.md`, D-025); `tests/tests/fuzz_corpus.rs` replays the
`parse_trace` and `buffer_diff` corpora on every CI platform. Older targets: `leaf_diff`
(modules 1-4), `tok_diff` (modules 5-7: all 12 built-in encodings and
seeded unknown encodings; scanners, helpers, converters, `initScan`,
`XmlParseXmlDecl`), `role_diff` (module 8: documents tokenized in the
prolog state and synthetic token sequences, as document and external
entity), `core_diff` (module 9: pool and hash table operation programs
with allocation failures, white-box).

## Next steps

1. DV-1 parity (D-034): stages 1-8 done (sizes, pool model, creation,
   untracked allocations, raw names, ELEMENT_TYPE/NS_ATT, release,
   refusal paths); the fuzz relation is exact. Not modelled (no reachable
   document): `m_unknownEncodingMem`, the once-per-run base copy of
   `copyEntityTable`; the child encoding-name charge needs a test (module
   12 handlers).
2. Module 11: the remaining gaps listed in REPORT.md (module 11 summary).
   `XML_UnparsedEntityDeclHandler` and `m_nsAtts` growth are compared since
   PR #18, the encoding argument of external entity parsers since PR #19
   (docs/EXTERNAL-ENTITY-ENCODING.md, `ext_encoding_diff`, no difference).
   Allocation failure injection at every allocation point is compared
   since D-058 (`oom_diff.rs`, 83,023 failure points equal). The W3C
   XML Conformance Test Suite is compared since D-059 (`w3c_diff.rs`,
   2,586 documents, 12,930 runs equal). libexpat's own test suite runs
   against the drop-in `libexpat.so.1` since D-060 (all but 12 tests of
   libexpat internals pass). A failure of the system allocator while
   parsing ends the parse with `NoMemory` since D-061 (`system_oom.rs`,
   835 failure points, none aborts), and while creating, configuring and
   resetting a parser since D-065 (103 failure points through the C
   interface, none aborts), including `XML_ParserCreate_MM` and an
   unknown encoding since D-067 (155 failure points, none aborts). libexpat's development branch is
   compared weekly since D-062 (`scripts/upstream-check.sh`). Large
   DocBook and DITA documents are measured against the default limits
   (D-063). Names by XML 1.0 Fifth Edition are an option outside parity
   since D-064 (`fifth_names.rs`; with the option all 306 Fifth Edition
   tests of the W3C suite are accepted). The
   unknown-encoding handler branch is compared through the C interface
   since D-057.
3. Part 2 of the coverage work is done on branch `part2-finish` (on top of
   `part2-unparsed`), PR #18: unparsed-entity handler,
   external entity bodies incl. `entityValueProcessor`, `m_nsAtts` growth
   vs C, quadratic namespaced duplicate check fixed, scaling test measured
   against C. The C-relative scaling test `ns_duplicate_check_scales_like_c`
   passed on ubuntu, macOS and Windows in CI run 38289234285 (debug build,
   best of 3, 10,000 -> 160,000 prefixed attributes, 118,910 -> 2,128,910
   bytes; port/C growth ratio 0.84 / 0.98 / 1.03, limit 3.0). It reports
   its measurement through `NS_SCALING_REPORT` (JSON) and an `ns-scaling:`
   stderr line; CI keeps the JSON as artifact `ns-scaling-<os>`
   (REPORT.md, Part 2, "Scaling report"). Not tested: the missing-report
   error path of the upload step, artifact names on a job re-run, the
   effect of the changed measurement order; the timing test keeps a low
   but non-zero flakiness risk (same section).
4. Full corpus merge of the Part 2 fuzz finds (only 40 curated
   `parse_trace` inputs for the namespaced duplicate check are committed).
5. Coverage (CI, `crates/expat` lines, full suite): main CI run
   38240812899 on a990a8ca measured 94.86 % (7,218 / 7,609, Linux); this
   branch (PR #18, CI run 38289234285) 95.10 % on Linux and macOS
   (7,238 / 7,611) and 95.07 % on Windows (7,233 / 7,608). The older
   94.95 % (REPORT.md, PR #13) was measured on an older tree (7,552 lines)
   and is not comparable with these. `scripts/coverage.sh` on this branch
   now runs the llvm-cov `report -dump` diagnostic with `-num-threads=1`
   (commit 1445f800, cherry-picked from PR #17's ec9cf645; only the
   evidence comment differs: PR #17, branch `q5-verification`,
   `docs/evidence/llvm-cov-dump-race/`). PR #17 (not merged) still holds
   the original commit and the evidence; the summary, missing-lines, JSON
   and lcov calls are unchanged. CI run 38299714072 on 1445f800: all 9
   jobs green, the Ubuntu coverage `-dump` step completed without SIGABRT,
   95.10 % lines. One successful run does not prove the race is gone (the
   earlier failure was intermittent). Integrated tree (PR #16 + #19 + #18,
   d655b6e3), CI run 38424278882 (all 9 jobs green): 95.12 % lines,
   95.39 % regions on ubuntu, macOS and Windows; 93.26 % functions on
   Linux and macOS, 93.25 % on Windows (lines 7,738 / 8,135 on Linux and
   macOS, 7,734 / 8,131 on Windows).
   These figures predate module 12 slices 1-4.
   After S1-S4 and the release preparation: PR #28 head b518a804, CI run
   39013629253 (all 9 jobs green), stable Rust 1.99.0, cargo-llvm-cov
   0.9.1, `full` run of `scripts/coverage.sh` (the `all-features` run and
   the uncorrected reports give the same totals), from the
   `coverage-<OS>` artifacts:
   - lines: 95.41 % on Linux and macOS (8,045 / 8,432), 95.41 % on
     Windows (8,041 / 8,428);
   - regions: 95.66 % on all three (14,074 / 14,712 on Linux and macOS,
     14,068 / 14,706 on Windows);
   - functions: 92.67 % on Linux and macOS (657 / 709), 92.66 % on
     Windows (656 / 708).
6. Module 12: public `expat::Parser` on top of `parse::Parser`. Slice 1
   (D-038, no callbacks), slice 2 (D-039, error texts and `Display`)
   and slice 3 (D-040, encoding and namespace options) are merged, and so
   is the S4 callback MVP (D-041, PRs #25 and #26). Next: an MVP
   release-readiness audit, not yet done and not a claim that the crate
   is release-ready. It is to review test and CI status, API and usage
   documentation, license and packaging, versioning, and the known
   limitations; after the MVP release the project moves to maintenance
   mode. The audit was done on 12ecc1a3 (2026-10-17); the owner chose crates.io,
   `expat` `0.1.0-beta.1` (experimental). Release preparation (README
   usage and limitations, `LICENSE`/`NOTICE` in the package, version and
   `publish` of `crates/expat`, the C header test moved to
   `public_api_diff.rs` so the packaged crate's tests build,
   `scripts/package-check.sh` in CI) is on branch
   `release-0.1.0-beta.1`; publishing, the tag and the release need the
   owner's approval. Deferred, with no commitment to implement: in-callback position
   through the crate-private `Sink` (D-037), default handler,
   stop/resume, external entity parsers (`getContext` with the oracle's
   salt, D-021), unknown-encoding handler, input context, salt from an
   entropy source behind `std`.
   `0.1.0-beta.1` was published on crates.io on 2026-10-18 (libexpat
   2.9.0 parity). `0.1.0-beta.2` (2026-11-16) carries everything since:
   libexpat 2.10.0 parity, the extended API, `expat-capi` (not
   published), fallible allocation (D-061, D-065, D-067) and the metadata
   change (description marked unofficial, `homepage`, `documentation`).
   `0.1.0-beta.3` (2026-12-13) follows libexpat 2.11.0 (D-069) and allows
   several external entity parsers created outside a handler in
   `expat-capi` (D-070).
   `0.1.0-beta.4` (2026-12-18) adds ClusterFuzzLite (D-071), the `xmlwf`
   and `run-xmltest` comparison (D-072), the rewritten README section on
   differences (D-073) and `EXPAT_ACCOUNTING_DEBUG` and
   `EXPAT_ENTITY_DEBUG` in `expat-capi` (D-074).
   `0.1.0-beta.5` (2026-12-19) carries the libexpat master fixes for
   CVE-2026-154165 (element declarations across parameter entity parsers,
   D-075), CVE-2026-141595 (D-076) and CVE-2026-141596 (D-077).
7. Phase 4: long fuzzing runs, coverage, benchmarks against C.
