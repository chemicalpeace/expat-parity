# Changelog

All notable changes are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.1.0-beta.5] - 2026-12-19

### Fixed
- Element declarations across parameter entity parsers (D-075), from
  libexpat master after 2.11.0 (PR #1575, CVE-2026-154165). An external
  parameter entity parser shares the document's DTD, including an element
  declaration in progress. libexpat 2.11.0 writes out of bounds when the
  entity's parser changes that declaration; the port did not write out of
  bounds, but reported a content model without nodes, and the C interface
  handed the program a zero-sized `XML_Content` block. Now an external
  entity reference fails (`XML_ERROR_EXTERNAL_ENTITY_HANDLING`) when its
  parser leaves the declaration changed, `<!ELEMENT` inside a declaration
  in progress is a syntax error, and closing or extending a group with no
  open group is a syntax error.
- Attribute defaulting (D-076), from libexpat master (PR #1535,
  CVE-2026-141595): a start tag reads only the declarations with a
  default value. Before, every start tag scanned all of the element's
  attribute declarations, so many `#IMPLIED` declarations made parsing
  time grow with their number times the number of start tags (5000
  declarations and 20000 start tags: 63 ms before, 4 ms after).
- Suspension inside a CDATA section of an internal entity (D-077), from
  libexpat master (PR #1545, CVE-2026-141596): the parse resumes inside
  the section. Before, as in libexpat 2.11.0, it resumed as document
  content, which gave wrong character data and a spurious
  `XML_ERROR_UNCLOSED_CDATA_SECTION`; libexpat 2.11.0 can also crash
  there.

### Added
- `ErrorCode::NotSafeToStart` (`XML_ERROR_NOT_SAFE_TO_START`, 45, from
  libexpat master): in the C interface, an external entity parser created
  outside a handler that cannot start because another parser holds the
  state it shares now fails with this code instead of leaving the error
  code unset. The installed `expat.h` is still 2.11.0's and does not name it.

## [0.1.0-beta.4] - 2026-12-18

### Added
- ClusterFuzzLite fuzzing in CI (D-071): `.clusterfuzzlite/` and two
  workflows, one on pull requests (10 minutes) and one daily (1 hour).
- `scripts/xmltest-check.sh` (D-072): builds libexpat 2.11.0's `xmlwf`
  against the drop-in library and runs libexpat's `run-xmltest` over the
  W3C XML Conformance Test Suite; the log must equal libexpat's
  `tests/xmltest.log.expected`. Runs in CI.

- `EXPAT_ACCOUNTING_DEBUG` and `EXPAT_ENTITY_DEBUG` (D-074): the C
  interface reads them when a parser is created or reset and writes
  libexpat's diagnostic lines to standard error, with the port's own
  source file and line. In the Rust API, `Parser::set_debug_output` sends
  the same lines to a function; the crate still does no I/O.
  `scripts/debug-output-check.sh` compares the output with libexpat's
  over the W3C suite in CI.

### Changed
- README: the section "Limitations" is now "Differences from libexpat",
  written for readers of the C interface, with the Rust API notes in a
  subsection (D-073). `EXPAT_MALLOC_DEBUG` and
  `EXPAT_ENTROPY_DEBUG` are documented as not read.

## [0.1.0-beta.3] - 2026-12-13

### Security
- The port follows libexpat 2.11.0 (D-069): CVE-2026-124317 (an unknown
  encoding's converter is not called for a sequence that extends past the
  input; the port did not read past the buffer before but stopped
  elsewhere than libexpat, divergence Q-5, now closed) and
  CVE-2026-134703 (the UTF-16 to UTF-16 converter never splits a
  surrogate pair; handlers of the port receive UTF-8 only and were not
  exposed). CVE-2026-128241 concerns `xmlwf`, which the port does not
  have.

### Added
- `.github/workflows/dropin.yml`: builds the drop-in `libexpat.so.1`
  from a release tag on Linux x86_64 and aarch64, runs libexpat's test
  suite against it and attaches the archives to the GitHub release
  (D-068).
- C interface: `XML_Parse64`, `XML_GetBuffer64` and `XML_ParseBuffer64`
  (libexpat 2.11.0).

### Changed
- Target libexpat 2.11.0 (D-069): names follow XML 1.0 Fifth Edition by
  default, including characters outside the Basic Multilingual Plane;
  U+00AA, U+00B5 and U+00BA are no longer name characters. The first
  `parse` call of a document parses its input in place; the input buffer
  starts at 1024 bytes and may grow beyond `i32::MAX`; event positions
  after an error in the first call and between calls follow 2.11.0. The
  allocation tracker charges 2.11.0's structure sizes.
- C interface: `XML_GetInputContext` and `XML_GetInputContext64` return
  `NULL` outside a handler; character data and default text are passed in
  pieces of at most `INT_MAX` bytes and stop when the handler clears
  itself; `XML_ExpatVersion` is `expat_2.11.0`. The drop-in library file
  is `libexpat.so.1.14.0`.
- `Parser::set_fifth_edition_names` and `Parser::fifth_edition_names` are
  deprecated: the Fifth Edition name rules are the default.
- README: a section on the C interface and the drop-in library.

### Fixed
- C interface: `XML_ExternalEntityParserCreate` outside a handler can
  create several parsers, as in libexpat; each takes its parent's state
  at its first use and keeps the parent busy until it is freed (D-070).
- `Parser::reset` (`XML_ParserReset`) keeps the input buffer, as
  libexpat does, so a pointer from `XML_GetBuffer` before the reset stays
  valid.

## [0.1.0-beta.2] - 2026-11-16

### Added
- Throughput on x86_64 Linux: manual workflow `bench.yml` and first figures (D-066).
- Public API, continued: `Parser::parse_with_events` (handlers chosen at
  run time), the position between calls (`current_line`,
  `current_column`, `current_byte_index`), event positions for handlers
  (`Events::position`, `Handler::position`, D-048), the buffer functions
  (`buffer`, `parse_buffer`, `parse_buffer_with`,
  `parse_buffer_with_events`) and `error_code` (D-049), stop and resume
  (`Stopper`, `Parser::stopper`, `is_suspended`, `resume`,
  `resume_with`, `resume_with_events`, D-050), the default handler
  (`Events::default_data`, `Events::expand_internal_entities`,
  `Handler::default_data`, D-051), the text of each event
  (`Events::event_text`, `Handler::event_text`,
  `Stopper::mark_default_current`, D-052), the declaration events
  (`Handler::xml_decl`, `start_doctype_decl`, `end_doctype_decl`,
  `entity_decl`, `unparsed_entity_decl`, `notation_decl`, `element_decl`,
  `attlist_decl`, `skipped_entity`, the matching `Events` flags,
  `ContentModel` and its parts) and `Parser::set_base` / `base` (D-053),
  the parser settings (`set_salt`, `set_encoding`,
  `set_return_ns_triplet`, `use_foreign_dtd`, `set_param_entity_parsing`
  with `ParamEntityParsing`, the billion laughs and allocation tracker
  limits, `set_reparse_deferral_enabled`, with their getters),
  `parsing_status` with `ParsingStatus`, `is_final_buffer`, `reset`,
  the same limits and status on `Stopper` for use inside handlers, and
  `Handler::take_base` (D-054), external entities
  (`Events::external_entity_ref`, `Handler::external_entity_ref`,
  `ExternalEntities`, `ExternalParser`) and `Handler::not_standalone`
  (D-055), `Events::input_context` with `Handler::input_context`,
  `Events::id_attribute` with `Handler::id_attribute`,
  `Parser::current_byte_count` and `Parser::input_context` (D-056),
  `Handler::unknown_encoding` with `EncodingInfo` (D-057).
- `crates/expat-capi` (not published): a first part of libexpat's C
  interface over the crate, compared with libexpat by
  `scripts/capi-check.sh` (D-047 to D-057).
- Allocation failure injection: the oracle's memory suite can fail from
  the n-th call on, and the port fails at the same C allocation through
  its tracker; every allocation point is compared (`oom_diff.rs`, D-058).
- The W3C XML Conformance Test Suite (xmlts20130923, not vendored) is
  compared with libexpat: 2,586 documents under five option sets
  (`w3c_diff.rs`, `scripts/w3c-check.sh`, D-059).
- Drop-in shared library (`scripts/build-dropin.sh`, `libexpat.so.1`) and
  libexpat 2.10.0's own test suite run against it
  (`scripts/runtests-check.sh`): every test passes except 12 that call
  libexpat internals (D-060).
- `docs/ROADMAP.md`: status and planned work against the points in
  "What a rewrite of libexpat needs" (libexpat maintainer, 2026-11-10).
- `scripts/doc-limits.sh` and `benches/docs/measure.c`: large benign
  DocBook and DITA documents measured against the default limits, C and
  port compared (D-063).
- `docs/RELEASING.md`, the procedure for following a libexpat release,
  and `scripts/upstream-check.sh` with a weekly workflow that compares
  the port with libexpat's development branch (D-062).
- `Parser::try_with_options` and `Options::try_encoding`: creating a
  parser reports a failure of the system allocator instead of aborting.
  Through the C interface, `XML_ParserCreate`, `XML_ParserCreateNS`,
  `XML_ParserCreate_MM` and `XML_ExternalEntityParserCreate` return
  `NULL`, `XML_SetEncoding` and `XML_SetBase` return `XML_STATUS_ERROR`
  and `XML_ParserReset` returns `XML_FALSE` in that case (D-065).
- The reference-count blocks and closures the port allocates with `Arc` or
  `Box` are preceded by a reservation of the same size, and a failure is
  reported instead of aborting; the memory suite of `XML_ParserCreate_MM`
  keeps its blocks in fallibly grown tables, behind a lock that does
  not allocate (D-067).
- `Parser::set_fifth_edition_names`: an option, off by default and not
  part of libexpat, that classifies name characters by XML 1.0 Fifth
  Edition instead of the Fourth Edition classes libexpat uses (D-064).
- `crates/expat-capi/tests/system_oom.rs`: fails each system
  allocation in turn while parsing and checks that none aborts (D-061).

### Fixed
- A failure of the system allocator while parsing ends the parse with
  `ErrorCode::NoMemory` instead of aborting the process (D-061).
- C interface: `XML_ParserFree` from an unknown encoding's `release`
  function freed the parser twice; external entity parsers can be created
  outside a handler; the amplification setters refuse external entity
  parsers; `XML_ParserCreate_MM` routes every allocation libexpat makes
  through the program's memory functions (D-060).

### Changed
- Crate metadata: the description now says the port is unofficial, and `homepage` and `documentation` (docs.rs) are set.
- `Parser::reset` returns whether the parser was reset (`false` for an
  external entity parser, D-055).
- Target and C oracle moved from libexpat 2.9.0 to 2.10.0 (D-042). The
  vendored sources are re-vendored byte for byte; the port follows every
  2.10.0 change that is observable: an entity declaration whose value
  fails is no longer reported (#1415), an empty first input of an
  external entity parser keeps the byte order mark and text declaration
  detection (#1444), attribute counts above `INT_MAX` are refused (#1450).

### Security
- CVE-2026-115506 (billion-laughs variants): the expanded size of an
  internal entity is computed on its first expansion and a reference
  whose expansion would exceed the amplification limits is refused before
  it is expanded, as in libexpat 2.10.0. A crafted document with 8 MiB of
  padding is now rejected in about 15 ms instead of about 30 s.

### Known limitations
- The parser never loads external entities itself. Stable Rust has no
  fallible `Arc` or `Box` constructor; the port reserves a block of the
  same size first, so memory taken by another thread in between can still
  make the process abort (D-067). See the README.

## [0.1.0-beta.1] - 2026-10-18

### Added
- Phase 0: target selection (libexpat 2.9.0), frozen in `docs/DECISIONS.md`.
- Phase 1: workspace, vendored C oracle, CI, debt check, documentation skeleton.
- Phase 2: oracle FFI, canonical trace format, differential harness, test
  vectors extracted from the upstream test suite, fuzz targets, harness
  self-test.
- Phase 3: the parser core ported bottom-up (modules 1-11: byte tables,
  name predicates, encoders, SipHash, tokenizer in every built-in
  encoding, prolog state machine, string pool and hash tables, parser
  state and buffer, content, attributes, namespaces, DTD, internal and
  external entity parsing, amplification limits, allocation tracker with
  exact parity to libexpat), each compared with the C oracle; see
  `docs/STATE.md` and `docs/REPORT.md`.
- Public API (module 12, the MVP): `Parser` (`new`, `with_options`,
  `parse`, `parse_with`), `Options` (encoding name, namespace separator),
  `Error` and `ErrorCode` with libexpat's texts, `Handler` with nine
  events and `Events` (D-038 to D-041).
- Prepared for publication as `expat` `0.1.0-beta.1` (experimental): the
  crate now carries `LICENSE` and `NOTICE`, and the README documents usage
  and limitations.

### Known limitations
- No default handler, DTD or entity declaration events, unknown-encoding
  handler, position in callbacks, or stop/resume; external entities are
  never loaded; real allocator failure aborts instead of returning
  `NoMemory`. See the README.
