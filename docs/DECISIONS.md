# Decisions

Append-only log. Each entry: id, date, decision, why, consequences.
Dates are 2026-10-11 unless stated otherwise.

## D-001 Target selection (Phase 0) — FROZEN (version moved to 2.10.0 by D-042)

**Decision:** port **libexpat 2.9.0** (tag `R_2_9_0`, commit
`a76b1174c1ea52abb639a4c69d52b630a8a106a2`).

### Hard requirements

| Requirement | libexpat 2.9.0 |
|---|---|
| Permissive license | MIT (`expat/COPYING`) |
| Pure computation on untrusted input | XML 1.0 tokenizer + parser; no I/O, no network (external entities are delegated to the caller) |
| Reference source + tests | `expat/lib` + `expat/tests` (~18.3k lines of C tests), OSS-Fuzz fuzzers in `expat/fuzz` |
| 3k–25k lines of C | `expat/lib/*.c,*.h`: 18,494 lines (`wc -l`, including headers and comments) |
| Deterministic | Yes, given a fixed hash salt (`XML_SetHashSalt16Bytes`); the salt only seeds internal hash tables |

### Scoring (0–5 per criterion; judgment calls, crates.io data fetched 2026-10-11)

"Absence" = absence of a mature pure-Rust equivalent (5 = nothing comparable).

| Candidate | License | Lib size (C lines) | Security relevance | Deployment | Absence | Test quality | Modularity | **Total** |
|---|---|---|---|---|---|---|---|---|
| **libexpat 2.9.0** | MIT | ~18.5k | 5 — long CVE record incl. CVE-2022-25235/25236/25315, CVE-2024-45490/45491/45492, CVE-2024-8176, CVE-2025-59375 | 5 — CPython `xml.*`, Firefox, Apple/Android platforms, many distros | 4 — no expat-compatible safe port on crates.io; xml-rs / quick-xml / xmlparser are mature but differ in API and DTD/entity semantics | 4 — large C unit suite, W3C xmltest runner, OSS-Fuzz | 3 — clean tok/role/parse layering, but `xmlparse.c` is a 9.7k-line monolith | **21** |
| libyaml 0.2.5 | MIT | ~10k | 3 | 4 | 1 — `libyaml-safer` (safe port), `unsafe-libyaml`, `yaml-rust2` | 4 — yaml-test-suite | 4 | 16 |
| LZ4 1.10 | BSD-2 | ~8k | 3 | 5 | 1 — `lz4_flex` (150M downloads; no HC) | 3 | 4 | 16 |
| giflib 5.2 | MIT | ~5k | 4 | 4 | 1 — `gif` crate; `giflib-rs` port exists | 2 | 4 | 15 |
| libinjection 4 | BSD-3 | ~4k + generated data | 3 | 3 | 1 — `libinjectionrs`, `barbacane-libinjection` | 4 | 4 | 15 |
| bzip2 1.0.8 | bzip2 (BSD-style) | ~5k | 3 | 5 | 0 — `libbz2-rs-sys` (42M downloads), already the optional backend of `bzip2` 0.6 | 3 | 4 | 15 |
| md4c 0.5 | MIT | ~7k | 3 | 3 | 1 — pulldown-cmark, comrak | 3 | 3 | 13 |
| cJSON 1.7 | MIT | ~3.5k | 3 | 4 | 0 — serde_json | 2 | 4 | 13 |

**Why libexpat:** highest security relevance and footprint of the field, and the
only candidate where no comparable memory-safe drop-in exists. Its size is at the
top of the allowed range; we accept that and cut *scope order*, never
verification (see D-004).

## D-002 Build configuration of the port

Match upstream's default CMake configuration: `XML_DTD`, `XML_GE=1`, `XML_NS`,
`XML_CONTEXT_BYTES=1024`, `XML_Char` = UTF-8 `char`. `XML_UNICODE` /
`XML_UNICODE_WCHAR_T` builds (UTF-16 `XML_Char`) are **out of scope** for v0.x;
UTF-16 *input documents* are in scope.

## D-003 Repository and visibility

Repository `chemicalpeace/expat-rs`. Initially requested private per the owner's
standing privacy instruction; the owner then explicitly asked for this project
to be **public** ("bu projeyi Public yap"), which supersedes it for this
repository only.

*Renamed to `chemicalpeace/expat-parity` on 2026-10-14; see D-036.*

**Blocker (2026-10-11):** the GitHub integration available to the agent lacks the
`repository_creation`/`administration` permission (`POST /user/repos` and the
GraphQL `createRepository` both return 403 "Resource not accessible by
integration"; installation uses *selected* repositories). The repository
therefore has to be created by the owner (public, empty) and added to the
integration's repository list; until then all work is committed locally and
pushed as soon as the remote exists. Recorded in `docs/STATE.md`.

## D-004 Scope order

Bottom-up, one module per iteration (see `docs/STATE.md` for the live list):
character tables → name predicates → UTF-8/16 encoders → SipHash →
tokenizer (`xmltok_impl.c`, UTF-8 / Latin-1 / ASCII / UTF-16LE/BE / unknown
encodings) → XML declaration and encoding detection → prolog state machine
(`xmlrole.c`) → parser core (`xmlparse.c`: pools, hash tables, content,
attributes, namespaces, DTD, entities, amplification limits) → public API →
optional C ABI. If time runs out, later modules are cut; already-ported modules
are never shipped with weaker verification.

## D-005 Crate layout

- `crates/expat` — the safe port, `#![no_std]` + `alloc` core with an `std`
  feature, `#![forbid(unsafe_code)]`.
- `crates/expat-oracle` — vendored C + shims, built with `cc`. **Test-only.**
  Contains `unsafe` FFI; every block carries a `SAFETY:` comment and
  `clippy::undocumented_unsafe_blocks` is denied. Never a dependency of
  `crates/expat`.
- `tests/` — the `expat-difftest` crate (harness, vectors, differential tests).
- `benches/` — the `expat-bench` crate (criterion).
- `fuzz/` — cargo-fuzz crate, excluded from the workspace (needs nightly).
- `crates/expat-capi` — deferred until the public API exists (D-004 order);
  started in D-047.

## D-006 Internal API for white-box differential tests

Bottom-up verification needs to compare internal modules before the public
parser exists. `crates/expat` exposes them only behind the non-default
`internal-api` feature as `expat::internal::*`, documented as unstable. The
default public API stays minimal.

## D-007 Toolchain

`rust-toolchain.toml` pins stable `1.99.0`. Fuzzing and Miri use nightly (CI
installs it explicitly); they never build release artifacts.

## D-008 Oracle configuration shim

Upstream generates `expat_config.h` with CMake. `crates/expat-oracle/shim/expat_config.h`
is a hand-written equivalent for D-002, with `/dev/urandom` as the entropy
source so the code compiles on Linux and macOS. The oracle always sets a fixed
16-byte hash salt, so entropy never affects output. Vendored files are
unmodified copies of `expat/lib/*` plus `COPYING` and `AUTHORS` (build-system
files `Makefile.am`, `*.cmake`, `libexpat.map.in` were not copied).

## D-009 White-box oracle shim

`shim/oracle_internals.c` textually includes the unmodified `xmltok.c` (with its
exported symbols renamed by `#define`) to reach `static` leaves such as the
byte-type tables and UTF-8 predicates. This is a build shim, not a change to
the vendored source.

## D-010 Definition of "equal"

The differential harness compares canonical *traces* (event stream + final
status, error code and position). The format and the equivalence rules
(coalesced character data, escaping) are specified in `docs/ARCHITECTURE.md`.
The trace is produced on the C side by `shim/oracle_trace.c` and on the Rust
side by `tests/src/trace.rs`; both must follow the same spec.

## D-011 Debt-check scope

`scripts/debt-check.sh` enforces the no-debt rules (no `todo!`,
`unimplemented!`, `TODO`/`FIXME`/`XXX`/`HACK`, no commented-out code
heuristics, no `unwrap()`/`expect(` in library code, every `#[allow` must carry
a `// reason:` justification on the same or previous line, no `unsafe` outside
`crates/expat-oracle` and `crates/expat-capi`). Test, bench and fuzz code may
use `expect("…")` because a panic is the assertion mechanism there.

## D-012 CI runs only after the remote exists

Until the remote exists (D-003) every CI job is executed locally with the same
commands as `.github/workflows/ci.yml` (`scripts/ci-local.sh`), and results are
recorded in `docs/STATE.md`. "CI green" in reports means *local* until the
first GitHub Actions run is visible.

## D-013 Remote exists; CI is GitHub Actions (supersedes the blocker in D-003 and D-012)

The owner created the public repository `chemicalpeace/expat-rs` and granted
the integration access. `main` was pushed and the first Actions run
(run 38147233705, commit `ebc8e89`) was green on every job: check, test on
`ubuntu-latest` and `macos-latest`, Miri, fuzz smoke. From now on "CI green"
means GitHub Actions. `scripts/ci-local.sh` stays as the local equivalent.

*Renamed to `chemicalpeace/expat-parity` on 2026-10-14; see D-036.*

Workflow from here: every change goes to a short-lived branch, a pull request
is opened, and it is merged into `main` only after CI on the PR is green.
History is never rewritten (no force-push, no rebase of pushed commits).

## D-014 Tokenizer representation (module 5)

`xmltok_impl.c` is a macro template instantiated per encoding family. The
port is one set of generic functions (`expat::tok::scan`) over a trait
(`expat::tok::Encoding`) whose methods are the template's macros. Decisions:

- **Offsets, not pointers.** A scanner gets a slice and a start offset; the
  end of the slice is the C `end`.
- **`nextTokPtr` is `Scanned::next: Option<usize>`**, `None` exactly when C
  leaves `*nextTokPtr` untouched. This is stricter than the parser needs, so
  the differential tests also pin when C writes the pointer.
- **Typed results.** `Scan::{Token, PartialToken, Invalid, Partial, ...}`
  instead of a signed `int`; `Scan::to_c` restores the C value and every
  differential check compares through it.
- **Arithmetic lint.** `scan.rs` allows `clippy::arithmetic_side_effects`
  module-wide, with the bound written down: offsets never exceed
  `buf.len() + 4` and slices are at most `isize::MAX` long. Indexing is still
  denied (`get` only), so no lookup can panic.
- **Functions that trust their input** (`nameLength`, `skipS`, `getAtts`,
  `charRefNumber`) read in C until a terminator, out of bounds on input that
  breaks their precondition. The port additionally stops at the end of the
  slice. Equality is required, and tested, only on input that meets the C
  precondition (the token the scanner accepted). This is not a divergence of
  observable parser behaviour: the parser only calls them on such tokens.
- **Latin-1/ASCII name predicates.** C stores `NULL` for them because their
  tables contain no lead-byte types; the port uses the UTF-8 predicates for
  every single-byte encoding, which are equally never reached.

## D-015 Oracle access to the C tokenizer

`shim/oracle_internals.c` exposes the scanners and helpers through each
encoding's `ENCODING` vtable (`oracle_tok_*`), so the same entry points serve
the UTF-16 encodings of module 6. The Rust wrappers (`expat_oracle::tok`)
call the C functions that rely on a terminator on a copy of the buffer
followed by a padding that ends every one of them (four NUL characters, then
`>">'>` for `getAtts` or `;` for `charRefNumber`), so the wrappers are safe
to call on arbitrary input and AddressSanitizer stays meaningful under fuzz.

## D-016 Windows in the CI matrix; width of line/column counters

`windows-latest` (MSVC) joins the test matrix. The oracle builds there with
upstream's own Windows entropy source (`random_rand_s.c`, selected by
`build.rs`; `shim/expat_config.h` defines the POSIX-only macros only outside
`_WIN32`).

libexpat's `XML_Size` is `unsigned long` in the default configuration
(`XML_LARGE_SIZE` off): 64-bit on Linux/macOS, 32-bit on Windows. The port
uses `u64` line and column counters on every platform, i.e. it matches C on
LP64 targets and does not replicate the 32-bit wrap-around of the Windows
build. The difference is only observable after 2^32 lines or columns. The
differential tests compare the wrap-around near `u64::MAX` on LP64 targets
and use small start values on Windows.

## D-017 Sign of stray bytes in `utf8_toUtf16`

`utf8_toUtf16` copies a byte that does not start a multi-byte sequence with
`*to++ = *from++`, i.e. through C `char`. For bytes `>= 0x80` (continuation
or malformed bytes) the result is `0xFF80..=0xFFFF` where `char` is signed
(x86-64 Linux, macOS on arm64, Windows: every CI target) and `0x0080..=0x00FF`
where it is unsigned (aarch64 Linux). The port sign-extends on every
platform, matching C on all CI targets. Such bytes never reach the converter
from the parser (the tokenizer rejects them first), so no parse result
depends on it. On targets with unsigned `char` the differential harness
accepts the zero-extended C value for exactly these units of the UTF-8
encodings (`expat_difftest::tok::utf16_units_equal`); everywhere else the
comparison is exact.

## D-018 UTF-16 and unknown encodings (module 6)

- **One trait for the whole `ENCODING`.** `Encoding` gains `is_utf8`,
  `to_utf8` and `to_utf16`. The converters take an input and an output slice
  and return `Converted { result, read, written }`: `read`/`written` are how
  far C moves `*fromP`/`*toP`.
- **UTF-16** is `tok::Utf16 { Little, LittleNs, Big, BigNs }`. A code unit that
  is not complete in the buffer classifies as `BT_NONXML` (C would read past
  the end). `isUtf16` (a host byte-order optimisation for `XML_UNICODE`
  builds) and the internal UTF-16 encodings are not ported (D-002).
- **Unknown encodings** are `tok::Unknown<C: Converter>`, built by
  `Unknown::new(map, Option<C>, ns)`, which fails (`InvalidMap`) exactly when
  `XmlInitUnknownEncoding` returns `NULL`. C passes the converter a pointer
  and the converter decides how far to read; the port passes the slice of
  the sequence, whose length the map defines. A multi-byte sequence that is
  not complete in the input makes `to_utf8`/`to_utf16` stop with
  `InputIncomplete` (for `to_utf16`, a full output is reported first, like
  C's loop condition); C reads past the end there. The tokenizer only
  accepts complete sequences, so the parser never gives a converter such
  input. The differential tests compare with C only on input that ends on a
  sequence boundary and pin the port's behaviour on the rest separately.
- **Oracle access.** The oracle's tokenizer entry points take an `ENCODING *`
  (`oracle_encoding(id)` for the built-ins, now including `big2_`;
  `oracle_unknown_new` for unknown encodings, with a table-driven converter
  that the Rust harness mirrors). The 256-entry byte maps and 65,536-entry
  converter tables are generated from a 64-bit seed, so the fuzz target
  explores maps and converters together with documents.
- **Padding for unknown encodings.** The oracle wrappers of the helpers that
  read until a terminator (D-015) pad with `>` instead of NUL for unknown
  encodings, because the map may make NUL a lead byte but must map `>` to
  itself.

## D-019 Encoding detection and the XML declaration (module 7)

- **`InitEncoding`** is `INIT_ENCODING` after `XmlInitEncoding(NS)`: the index
  of the encoding the application named and the namespace flag. C stores the
  index in the `isUtf16` byte and makes the parser's encoding pointer point at
  the init encoding until `initScan` overwrites it; the port returns the
  selected encoding from `init_scan` as `InitScan::encoding` (`None` exactly
  when C leaves `*encPtr` at the init encoding) and the parser will hold
  either state explicitly.
- **`Known`** names a built-in encoding (`Normal` or `Utf16`) and dispatches
  `XmlTok` to the generic scanners; `Known::from_index` is `NS(encodings)`.
- **`parse_xml_decl`** returns every out-parameter of `XmlParseXmlDecl` as C
  leaves it, including those written before a failure, so the differential
  test can compare all of them. `findEncoding`'s result is `FoundEncoding`:
  `Input` for C returning the document's own encoding (`UTF-16` read as
  UTF-16), `Known`, or `Unrecognized` (`NULL`).
- **`toAscii`** returns the converted byte as a C `char` (sign-extended,
  D-017). Declaration tokens never convert to a byte where the sign matters
  (that would need a converted `0xFF`).
- **Precondition.** Like C, `parse_xml_decl` is only specified for a token the
  scanner returned as `XML_TOK_XML_DECL`; on other input C can move past `end`
  and read out of bounds, while the port stays inside the slice. The oracle
  wrapper asserts the shape C needs (at least `<?xml?>`, whole characters) and
  pads the buffer; the harness calls it on every declaration token a scanner
  accepts.
- **Q-3** is resolved as "replicate" (DIVERGENCES.md).

## D-020 Prolog state machine (module 8)

- **State as an enum.** C keeps `PROLOG_STATE::handler` as a pointer to one
  of 51 static handler functions; the port stores `role::Handler` and
  `PrologState::token_role` dispatches on it to one method per C handler.
  The other fields (`level`, `role_none`, `include_level`,
  `document_entity`, `in_entity_value`) are public, like the C struct the
  parser reads and writes.
- **Tokens.** The handlers take the scanner's `Scan`. Only complete tokens
  and `XML_TOK_NONE` are listed in any handler; every other value takes the
  default branch, exactly like the negative C values.
- **Uninitialised fields.** `XmlPrologStateInit` does not set `level` or
  `role_none`; the port sets them to 0 and `Role::None`. Both are always
  written before they are read (`element1` sets `level`, every transition to
  `declClose` sets `role_none`), so this is not observable; the oracle shim
  zeroes its state too, and the differential tests compare the complete
  state after every token.
- **Counters** `level` and `include_level` are `u32` with wrapping
  arithmetic, like C's `unsigned`; they are bounded by the number of `(` and
  `<![INCLUDE[` tokens.
- **Oracle access.** `shim/oracle_role.c` includes the unmodified
  `xmlrole.c` (its two exported functions renamed, D-009) and maps the
  handler pointer to its index in declaration order; `oracle_role_run` can
  start from any state, which lets the tests check every handler with every
  token kind and keyword in one step.

## D-021 String pool, hash table and allocation accounting (module 9)

- **Same structure as C.** `pool::StringPool` keeps `STRING_POOL`'s two block
  lists (as vectors, C list head last), the `int` block sizes, and the three
  growth strategies of `poolGrow` (reuse a free block, enlarge the newest
  block in place when the current string starts it, or allocate a new block
  of `max(1024, 2 x (end - start))`), plus `poolClear`'s list order. The
  hash table keeps `HASH_TABLE`'s slot layout. This is not cosmetic: the
  slot order is observable (the parser iterates `dtd->prefixes` and the
  general entities to build the context string of an external entity
  reference, `getContext`), and the exact allocation sizes are what the
  allocation tracker (`XML_SetAllocTrackerMaximumAmplification`) and a
  failing allocator see. Whether module 11 replicates the tracker's byte
  counts for all parser structures is decided there; the pool and table
  already report C's sizes.
- **Handles instead of pointers.** Pool strings are `PoolStr { block,
  start, len }` (block numbered from the oldest in use, which is stable
  because only the newest block changes), read with `StringPool::get`.
  Table entries live in an arena and are named by `EntryId` (insertion
  index, valid until `clear`); slots hold ids. Each entry owns its key (C
  points at a pool string that outlives the entry). A stale handle is a
  logic error but memory-safe.
- **Allocation accounting.** `heap::Heap` receives every `MALLOC`,
  `REALLOC` and `FREE` the C code would make, with C's size
  (`offsetof(BLOCK, s) + size` for blocks, `sizeof(NAMED *) x size` for
  slot arrays, the caller's `createSize` for entries); `false` makes the
  operation fail exactly where C's would, leaving C's state (for example a
  failed first table allocation sets `power` without slots; an insertion
  that fails after doubling keeps the doubled table). Sizes use the target's
  pointer width, so they equal C's on every platform. The port allocates
  with Rust's allocator; `heap::Unlimited` never refuses.
- **Hash width.** C truncates the 64-bit SipHash value to `unsigned long`
  (32 bits on Windows); the port uses `core::ffi::c_ulong`, so its slot
  layout equals C's on each platform. Unlike D-016 (counters), this is a
  free choice with no correctness cost, and it keeps `getContext` output
  identical to C everywhere.
- **Preconditions.** Keys and the strings given to `poolCopyString`,
  `poolCopyStringNoFinish` and `poolAppendString` are C strings (no NUL);
  C would stop at a NUL (and its `keyeq` can then read out of bounds). The
  port asserts this in debug builds; the parser only passes names.
- **C quirk kept:** `poolAppendString` of an empty string to a pool without
  blocks returns `NULL` (nothing was allocated, so `start` is `NULL`), which
  callers report as out of memory; the port returns `Err(NoMemory)`. The
  parser only appends non-empty constants, so this is not observable through
  the API. Found by the random differential programs.
- **Oracle access.** `shim/oracle_core.c` textually includes the unmodified
  `xmlparse.c`, every exported symbol renamed with `oracle_p_` (D-009), and
  interprets operation programs on a parser created with
  `XML_ParserCreate_MM` whose allocation hooks record and refuse requests
  (the allocation tracker is disabled). Runs are serialised by a lock in
  `expat-oracle` because the hooks use global state.

## D-022 Optimised dev/test builds of the port, harness and oracle

`Cargo.toml` sets `opt-level = 2` in the `dev` profile (which `cargo test`
uses) for `expat`, `expat-difftest` and `expat-oracle` (the C oracle is then
built with `-O2` too, as it already is for fuzzing). Debug assertions and
overflow checks are profile settings that stay on, so nothing that is checked
changes; the differential suites just run 10-20 times faster (whole
workspace 208 s -> 57 s including the build on the 2-core sandbox,
`tok_diff.rs` 163 s -> 8 s). Miri ignores `opt-level`. Taken in module 9
because each module adds heavy differential tests.

## D-023 Parser core without the DTD (module 10)

`expat::parse` ports the processors of `xmlparse.c` that a document
without a document type declaration reaches: `XML_Parse`,
`XML_GetBuffer`, `XML_ParseBuffer`, `callProcessor` with reparse deferral,
`prologInitProcessor`/`prologProcessor`/`doProlog` (roles without a DTD),
`processXmlDecl`, `contentProcessor`/`doContent`, `storeAtts`,
`addBinding`/`freeBindings`, `storeAttributeValue`/`appendAttributeValue`,
CDATA sections, `epilogProcessor`, the reports of PIs and comments, the
implicit `xml` binding (`setContext(implicitContext)`), the position and
byte-index getters, and the billion-laughs counters
(`accountingDiffTolerated`).

- **Handlers.** C behaves differently depending on whether a handler
  pointer is set (for example `m_eventPtr` after an empty element), so
  which handlers are set is parser configuration (`HandlerSet`) and the
  callbacks are one `Handler` object passed to `parse`. The start handler
  receives `XML_GetSpecifiedAttributeCount` as an argument. The default
  handler, `XML_StopParser`/`XML_ResumeParser`, external entity parsers and
  the unknown-encoding handler belong to the public API (module 12); the
  status checks after every token (`XML_SUSPENDED`, `XML_FINISHED`,
  `m_reenter`) are ported now and become reachable then.
- **Buffer exactly like C.** `m_buffer`/`m_bufferPtr`/`m_bufferEnd`/
  `m_bufferLim` are offsets into a `Vec<u8>` whose length is the C
  allocation; the first allocation (2 x 1024), the doubling, the 1024
  context bytes kept before the parse position, the in-place move and the
  overflow checks follow `XML_GetBuffer`. This is observable: the
  reparse-deferral heuristic reads the free space and
  `m_lastBufferRequestSize`, and decides when a partial token is scanned
  again (and with it chunk-dependent results such as Q-1/Q-2). Event,
  position and parse-end pointers are `Option<usize>` offsets (`None` =
  `NULL`).
- **Encodings.** `m_encoding` is `Enc::Init(InitEncoding)` until detection
  decides, then `Enc::Known`; the processors are generic over
  `tok::Encoding` and instantiated per family (`with_known!`). When the XML
  declaration switches the encoding, `doProlog` returns and the next token
  is scanned in the new encoding, which is what C's loop does.
- **Structures.** Element types, attribute ids and prefixes live in the
  module 9 hash tables (slot order is C's; it becomes observable through
  `getContext` with external entities); the `name[-1]` flag of an
  attribute id is a field; bindings are an arena with C's free list. Open
  tags keep a copy of their raw name, so `storeRawNames` has nothing to do.
  Expanded element names are computed when the tag starts; C rebuilds the
  same bytes at the end tag from the binding's URI, which cannot change
  while the tag is open. The duplicate check for prefixed attributes
  (`m_nsAtts`, a hash table with version stamps) is a list of
  (SipHash value, expanded name) pairs per start tag with C's comparison
  rule (same hash, and the stored name starts with the new one); entries
  with equal hashes share a probe sequence in C, so both find the same
  duplicates.
- **`errorProcessor`** returns `m_errorCode`. After an error, a later
  `XML_Parse` whose processing the reparse-deferral heuristic skips resets
  `m_errorCode` to `XML_ERROR_NONE`, and the next call then succeeds. The
  port does the same (found by `buffer_diff`, see REPORT).
- **Allocation accounting.** The parser does not announce allocations
  beyond those of the hash tables (with an unlimited heap). Without a
  failing allocator or an allocation-tracker limit nothing observable
  depends on them; whether the port replicates the tracker's byte counts
  for every parser structure is still decided in module 11 (D-021).
- **Salt.** `Parser::new` takes the 16-byte hash salt: the core crate is
  `no_std` without an entropy source. The public API (module 12) chooses
  where it comes from; the differential harness uses the oracle's fixed
  salt.
- **Scope boundary.** Any `doProlog` role that belongs to a document type
  declaration, and a declared general entity (which only a DTD can
  create), stops the parser with `Stop::DtdNotPorted`, never with a guessed
  libexpat error. The trace adapter reports such documents separately and
  every differential test counts them; module 11 removes the variant.
- **Oracle additions.** `oracle_options` gains `buffer_api` (each piece fed
  through `XML_GetBuffer(2n + 3)` + `XML_ParseBuffer(n)`, so the request
  size differs from the data) and `no_reparse_deferral`.
  `oracle_buffer_run` (`shim/oracle_core.c`, which includes `xmlparse.c`)
  feeds a document with an operation list and writes the buffer state
  after every operation; operations never parse bytes the caller did not
  write (comparing uninitialised C memory would be meaningless).

## D-024 Q-1 and Q-2: replicate (module 10)

Both quirks are in `epilogProcessor`: a CR at the end of the available
input is a partial `XML_TOK_PROLOG_S` that the epilog consumes, so its
line break is counted when the chunk ends there and again when an LF
follows in the next chunk (Q-1), and a final CR is consumed only when it
arrived in a non-final chunk (Q-2). Decision: **replicate**. XML 1.0
§2.11 governs the characters passed to the application, and libexpat
passes none for white space in the epilog in either case; error and
position reporting is not specified by XML 1.0. The difference is a
position after the root element, never an event, an error or a
well-formedness verdict, so there is no specification violation to fix,
and replicating keeps the port equal to C under every chunking.
Regression tests: `tests/tests/parse_diff.rs::q1_q2_epilog_line_breaks_replicate_c`
(the reproducers whole and in 1-byte chunks, compared with C and pinned to
C's values), `crates/expat/src/parse/tests.rs::epilog_cr_lf_split_counts_two_lines_like_c`,
and the chunk-dependence pin of the upstream vectors.

## D-025 Versioned fuzz corpora and a corpus replay test (module 10)

The committed corpus of every fuzz target is test data with a documented
origin (`docs/FUZZING.md`): a libFuzzer merge of the previous corpus, the
working corpus of the logged runs and deterministic seeds
(`expat_difftest::fuzzcase::seeds`, constant seed, `fuzz_seeds` binary).
What a fuzzing run discovers is not reproducible bit for bit (libFuzzer
draws a random seed per run), so the merged result is committed instead of
being regenerated in CI. The checks of the whole-parser targets live in
`expat_difftest::fuzzcase`, so the fuzz targets and
`tests/tests/fuzz_corpus.rs` run the same code; the replay test makes the
corpora part of the ordinary suite on Linux, macOS and Windows.
`scripts/fuzz-smoke.sh` fails for a target without a committed corpus
instead of creating an empty one. The raw libFuzzer logs of the runs
reported in REPORT.md are kept, trimmed, in `docs/fuzz-logs/`.

The harness gained `ParseOptions::ns_triplets` (`XML_SetReturnNSTriplet`)
after an injected bug in the triplet-dependent duplicate-attribute check
went undetected (REPORT.md, module 10).


## D-026 Security defaults of the DTD port: identical to C (module 11)

Specification: `docs/DTD-SECURITY.md` (written before the port, with
`xmlparse.c` line references). The port keeps every default and every
check of libexpat 2.9.0: parameter entity parsing `Never`, internal
entities expanded, billion-laughs protection with maximum amplification
100.0 and activation threshold 8 MiB, the same recursion, standalone and
`is_internal` checks at the same places, and the same error codes and
positions. The core crate has no I/O; external entities are read only by
a caller's handler (module 12), so the library itself never fetches a
resource, like C.

Stricter defaults were evaluated (no internal entity expansion, a lower
amplification limit, a cap on entity nesting or replacement text size)
and rejected as defaults: each changes the result for documents C
accepts, which would be a divergence without a specification bug to
justify it. Callers can already tighten the amplification limits through
the same setters as in C (opt-in). No security check may be relaxed to
make a differential test pass; a mismatch is fixed at its root cause or
recorded in DIVERGENCES.md.

## D-027 Declarations: data structures (module 11a)

- **Entities.** `ENTITY` is `dtd::Entity` in the module 9 hash tables
  `general_entities` and `param_entities` (slot order is C's; it becomes
  observable through `getContext`). The replacement text is an
  `Arc<[u8]>` so the expansion (11b) can scan it while the parser state
  changes; `Arc` rather than `Rc` keeps the parser `Send`.
  "Created by this lookup" is C's `entity->name == name` test.
- **Content models.** The scaffold mirrors `CONTENT_SCAFFOLD` (reused
  between declarations like C's array) and `build_model` produces a flat
  node array in C's order (children contiguous), so neither building,
  printing nor dropping a model recurses; models nested 20,000 deep are
  compared with C.
- **`defaultAttForName`** is a `BTreeMap` from attribute id to the index
  of the first definition: C's table is private and its slot order is
  never observable; lookups are the same. `storeAtts` uses it exactly where
  C does (found by an injected bug, REPORT.md).
- **Temporary pool contents** (`m_doctypeName`, `m_declAttributeType`,
  notation names) are owned `Vec`s. C's `poolClear` leaves dangling but
  non-`NULL` pointers that are only tested, never read (for example
  `m_doctypeSysid` after the internal subset starts); the port keeps the
  `Option` set in those places so the same tests give the same result.
- **Scope boundary (11a).** Expanding a declared internal entity
  (content, attribute value, parameter entity in the prolog) and the roles
  that only external parameter entities produce (text declaration,
  conditional sections, inner PE references) still return
  `Stop::DtdNotPorted`; the not-standalone and external-entity-reference
  handlers belong to the public API (module 12) and behave as unset, like
  C without them.

## D-028 Entity expansion: event pointers and the free-entity count (module 11b)

- **Event pointer of an open entity.** C decides whether `doContent`,
  `doCdataSection` and `doProlog` write `m_eventPtr`/`m_eventEndPtr` or the
  `internalEventPtr`/`internalEventEndPtr` of the innermost open internal
  entity by comparing `enc != parser->m_encoding` (`xmlparse.c` 3587-3593,
  5524-5530). The port has no encoding pointers; it asks the encoding
  (`tok::Encoding::is_internal`, true only for the internal UTF-8
  encodings that replacement text is scanned with). `m_encoding` is never
  one of them (`XmlGetInternalEncoding` returns distinct structures in C),
  so the test is equivalent. The guarded writes of `storeAtts`,
  `appendAttributeValue` and `storeEntityValue`
  (`if (enc == parser->m_encoding) parser->m_eventPtr = ...`) are
  `Parser::ev_doc`. Effect: an error inside an expansion reports the
  position of the outermost reference in the document, like C (verified
  by the curated cases; the injected bug I4 in REPORT.md breaks 254 pairs).
- **Open-entity lists** are three `Vec<OpenEntity>` (innermost last)
  instead of C's linked lists; only the head is ever accessed.
- **`m_freeEntities`** (C's free list of `OPEN_INTERNAL_ENTITY` records
  reused by `processEntity`) is kept as a count only (`free_entities`).
  Nothing observable reads the list except through allocation: reusing a
  record avoids a `MALLOC` of `sizeof(OPEN_INTERNAL_ENTITY)`, which matters
  for the allocation tracker (11c). The count lets the tracker charge
  exactly the allocations C makes.

## D-029 Billion-laughs limits: setters, bounded tests, Q-4 (module 11b2)

- **Setters.** `Parser::set_billion_laughs_maximum_amplification` and
  `set_billion_laughs_activation_threshold` mirror
  `XML_SetBillionLaughsAttackProtection*` (`xmlparse.c` 3099-3148): NaN
  and values below 1.0 are refused, any threshold is accepted, both may be
  called at any time. The refusal on non-root parsers needs external
  entity parsers (11d / module 12) and is tested there.
- **Defaults stay C's** (100.0, 8 MiB; D-026). No limit is relaxed for a
  test: the tests set limits only through the same setters as C.
- **Harness options.** The oracle gained `limits` (all four setters; the
  allocation tracker pair is used from 11c), `trace_accounting` (the
  direct/indirect counters are compared, not only outcomes),
  `text_digest` (character data as length + FNV-1a 64, so traces of
  multi-megabyte expansions stay small) and `heap_cap` (capped
  `XML_ParserCreate_MM` allocator). The fuzz target's second selector byte
  uses bit 7 for small limits (factor 1-4, threshold 0-480 bytes) with the
  counters traced.
- **Bounded tests.** Every amplification comparison is bounded in input
  size, wall-clock time and memory (`expat_difftest::bounded`; table in
  DTD-SECURITY.md). The counting allocator needs `unsafe`, so it lives in
  `expat-oracle` (D-011).
- **Q-4.** libexpat's `epilogProcessor` adds `NULL - s` to the direct
  counter for a name at the end of the buffer (undefined behaviour; the
  parse ends with error 9 regardless). The port counts 0 bytes for that
  token; the harness masks the counter line only in that exact situation
  (DIVERGENCES.md Q-4). Replicating an address-dependent value is
  impossible and would not be meaningful.

## D-030 Allocation tracker: charge at least C's bytes, no later (module 11c)

- **What C does.** libexpat 2.9.0 counts every `MALLOC`/`REALLOC` of a
  parser (`expat_malloc` 898-950, `expat_realloc` 987-1060) as
  `sizeof(size_t) + EXPAT_MALLOC_PADDING + size` and refuses an allocation
  (`XML_ERROR_NO_MEMORY`) when the new total is at or above the activation
  threshold (64 MiB) and `total / countBytesDirect` exceeds the maximum
  amplification (100.0) (`expat_heap_increase_tolerable` 860-894). Two
  allocations are deliberately outside the tracker: the input buffer
  (`XML_GetBuffer`, plain `malloc_fcn`, "to leave limiting the input size
  to the application", 2601-2603) and the content models given to the
  element declaration handler (6442, 8780).
- **Decision: charge, do not replicate byte for byte.** The port keeps its
  own data structures (owned `Vec`s, D-021, D-027), so it cannot count C's
  allocations. It *charges* its tracker (`parse::tracker`) at the point
  where C allocates, or earlier, at least the bytes C allocates:
  exactly C's sizes for the structures whose growth the port replays
  (string pools through `PoolShadow`, which replays `poolGrow` on lengths
  only; hash tables through `heap::Heap`; `TAG` structures, their name
  buffers and the free list; namespace bindings and their URI buffers;
  `m_atts`/`m_nsAtts`; open-entity records with C's free list (D-028);
  default-attribute arrays and their per-element tables; the content-model
  scaffold and group connector); and an upper bound,
  `CREATION_CHARGE` = 16 KiB, for the parser creation (3,040-3,059 bytes in
  C on 64-bit targets, checked on every CI platform by
  `creation_charge_covers_c`) plus the small fixed allocations the port
  does not replay one by one. Like C, the port does **not** charge the
  input buffer; charging it would make the port refuse large documents
  that C accepts at the default limits, which D-026 rules out.
- **Why.** Byte-exact replication would tie the port to C's structure
  layouts (`sizeof` per platform) and to every incidental allocation,
  for no security gain. The property that matters is one-sided: whenever
  libexpat refuses through its tracker, the port must refuse too. Charging
  at least as much, no later, gives it, because both sides count the same
  direct bytes (`parse::accounting`), so the port's ratio is never lower
  at any point of the parse.
- **Consequence (divergence DV-1).** The port's total is above C's by a
  margin. It is not only the creation bound (11,764-13,352 bytes): the
  pool shadow's `POOL_SLACK` can add a whole pool block (up to 32 MiB at
  the default limits), and `ELEMENT_TYPE` and, on Windows, `NS_ATT` are
  charged 8 bytes above C per entry. At the default limits the port
  refuses documents C accepts in two measured windows (W1, 671,180-671,312
  bytes; W2, 340,585-340,588 bytes; DIVERGENCES.md DV-1). It is
  fail-closed (`XML_ERROR_NO_MEMORY`, as from C's tracker).
- **Correction (2026-10-12, D-034).** The claim "at least C's bytes" did
  not hold: `BINDING` and `NAME_AND_DEFAULT_ATTRIBUTE` were charged 8 bytes
  below C's `sizeof` on 64-bit targets, so the port accepted documents C
  refuses at the default limits (DIVERGENCES.md R1). The sizes now come
  from C's field lists with the target's layout rules and are compared
  with the C compiler on every CI platform. The relation "port >= C" was
  only ever tested at the end of the parse, not at every allocation
  event; D-034 replaces this decision's "upper bound" approach by exact
  per-event parity in stages.
- **Verification.** `tests/tests/tracker_diff.rs` (groups in REPORT.md,
  module 11c), the tracker relation in the `parse_trace` fuzz target
  (`expat_difftest::tracker::check_from`), injected bugs K1-K7.

## D-031 External entities through test handlers (module 11d)

- **What C does.** libexpat never reads an external entity itself. It
  calls `XML_ExternalEntityRefHandler` with `getContext` (general
  entities) or a NULL context (parameter entities, the external subset),
  base, system and public identifier; the application may create an
  external entity parser and feed it. Returning `XML_STATUS_ERROR` stops
  the parse with `XML_ERROR_EXTERNAL_ENTITY_HANDLING` (21).
- **Decision.** The differential harness uses test handlers on both sides
  with identical, deterministic behaviour (trace the arguments, then fail
  or accept). In step D2 the accepting handler additionally reads the
  entity from an in-memory map keyed by system identifier, through an
  external entity parser; no file or network access exists in the
  library, the oracle shim or the harness. The port's `Handler` gets
  `external_entity_ref` and `not_standalone`, refusing by default.
- **Why.** Equal handler calls and arguments are the observable contract
  of this part of libexpat; an in-memory resolver keeps the tests
  hermetic and bounded.

## D-032 External entity parsers share the root's state by move (module 11d step D2)

- **What C does.** `XML_ExternalEntityParserCreate` (`xmlparse.c`
  1680-1863) creates a child that, for a parameter entity or the external
  subset (NULL context), uses the parent's `DTD` pointer, and for a
  general entity gets a copy (`dtdCopy`) plus the parent's namespace
  bindings and open entities from the context string (`setContext`).
  Every child allocates through the root parser's allocation tracker and
  counts its bytes as indirect in the root's billion-laughs accounting
  (`getRootParserOf`). `XML_ParserFree` of the child frees what it owns;
  a shared DTD's growth stays with the root.
- **Decision.** The port has no shared pointers: the parent passes an
  `ExternalEntities` factory to `Handler::external_entity_ref`; the
  `ExternalEntityParser` guard moves the shared parts (DTD and its pool
  shadows for parameter entities, tracker and accounting always) into the
  child and back when it is dropped. The parent cannot run in between: it
  is suspended inside its handler. On drop, a general entity parser's
  tracker count returns to its value before the creation (C frees the DTD
  copy too); a parameter entity parser releases its creation charge and
  everything it owns itself (`Tracker::own_bytes`, open-entity structures,
  `m_atts` growth), keeping the DTD's growth charged.
- **Why.** Moving ownership gives C's sharing semantics without
  `unsafe`, reference counting or interior mutability, and makes "the
  parent is suspended" a compile-time fact. Releasing the child's own
  structures is required for the tracker relation (D-030): without it the
  port's count grew by about 1 KB per parameter entity parser and refused
  at the default limits where C succeeds (REPORT.md, module 11d step D2).
- **Verification.** `tests/tests/external_parser_diff.rs` (groups in
  REPORT.md), the `parse_trace` fuzz target with external entity bodies,
  injected bugs E1-E14.

## D-033 Coverage is measured in CI on every platform, corrected for an llvm-cov artefact (PR #13)

- **Problem.** Module 11 step E measured coverage once, locally, without
  `tok_diff::upstream_vectors_every_offset` and without doctests. Reports
  of several test binaries together also lose counts: llvm-cov registers
  a zero-count dummy record (hash 0) of a function some binary links
  unused when no profile hash of that name has bit 60 clear, and then
  skips the real record of later binaries (REPORT.md, "Coverage on every
  CI platform").
- **Decision.** A `coverage` job on the `test` matrix (ubuntu, macOS,
  Windows) runs `scripts/coverage.sh`: cargo-llvm-cov 0.9.1, pinned stable
  toolchain, `--release`, both commands of the `test` job, no test
  skipped, no coverage exclusion beyond the step E report filter (harness,
  oracle, benches, fuzz, vendored C). Each run is reported raw and
  corrected; `scripts/coverage_fix_profdata.py` adds a hash-1 record for
  every profile name whose hashes all have bit 60 set, so the dummy
  lookups end in `hash_mismatch` and are dropped. The corrected report is
  the quoted figure. Doctests are not measured in CI: they need nightly,
  whose coverage was unusable when this was set up; the script keeps
  `nightly` and `nightly-doctests` modes for a manual re-check.
- **Why.** The figure must not depend on the platform or on the order in
  which llvm-cov loads binaries; with the correction Linux and macOS
  produce identical line sets. The correction only lets llvm-cov use
  counts the profile already has; it adds no test and hides no code.
- **Verification.** Locally the corrected line set equals the union of
  the per-binary reports; CI run 38220630479 (raw and corrected per
  platform in `docs/coverage/ci-2f6a37a-*.txt`).

## D-034 Allocation tracker: exact parity with C, in stages (DV-1, R1; owner decision 2026-10-12)

- **Finding.** Two structure sizes were below C's `sizeof` (R1, a
  reverse violation of D-030) and DV-1 was wider than documented (the
  pool-slack window W2 cost a whole pool block). Both were invisible to
  tests that compared only the final tracker counts of small documents.
- **Decision (owner, option B).** The port's tracker is brought to C's
  exact count, allocation event by allocation event, in separate commits;
  limits are never loosened and no fake charge is added to make streams
  match. The stages as done:
  1. sizes from C's field lists with the target's C layout
     (`parse::c_layout`), compared with the C compiler's
     `sizeof`/`offsetof` on every CI platform (`tracker_sizes.rs`);
     `BINDING` 56 and `NAME_AND_DEFAULT_ATTRIBUTE` 24 (R1 closed; PR #14);
  2. exact pool model, `POOL_SLACK` removed: `PoolShadow` replays
     `poolAppend` (whole characters, growth while the rest does not fit),
     `poolAppendChar(s)`, `poolCopyString(N|NoFinish)`, `poolChop`, at
     every pool call site in C's order (W2 closed);
  3. creation as C's allocations: the parser structure, `m_atts`,
     `m_dataBuf`, the DTD and the protocol encoding name, with this
     target's C sizes (3,040 bytes on 64-bit Unix, 3,008 on Windows x64,
     whose `XML_ParserStruct` has four 4-byte `unsigned long` members);
     an external entity parser's creation charged allocation by
     allocation with C's frees on a refusal (W1 closed);
  4. the allocations the old creation bound covered: the implicit
     namespace context through `setContext`, the external subset's
     entity under C's static name, `setElementTypePrefix` unconditional;
     4b: `dtd->entityValuePool`'s first block at the start of
     `storeEntityValue`;
  5. the raw tag name charged where C copies it (`storeRawNames` after
     every successful `doContent`), the tag buffer doubled only while
     smaller than the name length plus one;
  6. `ELEMENT_TYPE` and `NS_ATT` at C's sizes;
  7. `XML_ParserFree` replayed event by event in C's order for the root
     and every child parser;
  8. refusal paths at C's state, found when the fuzz relation was made
     exact: C does not check the `lookup` of an `xmlns:` prefix in
     `getAttributeId` (`xmlparse.c` 7650-7652; the id keeps a NULL
     prefix and the parse goes on), `XML_ROLE_ENTITY_VALUE` hands the
     handler what `entityValuePool` holds after a refused growth (NULL
     without a first block, otherwise the whole characters `poolAppend`
     wrote), and a tag whose buffer cannot grow is already on
     `m_tagStack`.
- **Gate.** The oracle emits C's tracker events (malloc, realloc, free,
  refusals: size, `xmlparse.c` line, running `bytesAllocated`, peak) and
  the port the matching stream. `tracker_events.rs` and
  `tracker_stages.rs` require equal streams from creation through
  `XML_ParserFree`, both ending at 0, and equal traces; the fuzz targets
  and every corpus relation (`tests/src/tracker.rs`) require equal traces
  under the caller's options and, with the threshold at C's final count
  and at half of it (amplification 1.0), equal traces and equal event
  streams. "Port refuses, C accepts" is a failure like the reverse.
- **Never looser.** The port must never accept a document C refuses; a
  stream difference in that direction is a security defect to be fixed
  before merging, never an accepted divergence. The old fallback (return
  to a creation upper bound and a pool slack) no longer exists in the
  code; a difference in the "port refuses" direction is fixed at its
  cause too.
- **Why derive rather than hard-code.** The library cannot link the C
  oracle (it is safe Rust without a C build), so the sizes are computed
  in Rust from the same field lists; the oracle comparison in CI makes a
  mismatch on any platform a test failure instead of a silent
  under-count.
- **Not modelled (no reachable document):** `m_unknownEncodingMem` (no
  unknown-encoding handler before module 12); the external entity base
  copied once per run of equal base pointers in `copyEntityTable` (the
  port copies each, an over-count; bases are always NULL without a base
  setter). The child encoding-name charge has no test.

## D-035 Unknown-encoding `toAscii` reads past `fromLim`: replicate inside the data, never outside it (Q-5, 2026-10-12)

- **Finding.** The random test `init_diff::xml_decl_in_every_builtin_encoding`
  found `XmlParseXmlDecl` with an unknown encoding reporting a different
  error position than C (seeds `0x52f43d23123766f6`: port 7, C 8;
  `0xfe8d9b29cbd0ff22`: port 9, C 11). Root cause in C: `toAscii` starts
  at trailing bytes; `unknown_toUtf8` converts the whole sequence of a
  byte the map makes a lead byte even past `fromLim` and then never meets
  `fromLim` again (`xmltok.c` 1281-1292). At the end of the data this is
  an out-of-bounds read in libexpat 2.9.0, shown with ASan and MSan
  through the public API (`docs/evidence/q5`, DIVERGENCES.md Q-5).
- **Decision.** The port converts exactly the bytes C converts as long as
  they are inside the data (`Encoding::to_utf8_until`, the converter loop
  of `unknown_toUtf8` with `fromLim` at `lim` on the whole buffer), so the
  error code, byte index, line and column equal C's. Where C would read
  past the data, the port stops (`InputIncomplete`, `toAscii` = -1); it
  never models indeterminate memory. Built-in encodings are unchanged
  (`to_utf8_until` defaults to `to_utf8` on `buf[from..lim]`).
- **Why.** The positions are observable through `XML_GetCurrentByteIndex`
  and the column, so they must be equal wherever C is defined; C's result
  past the data depends on memory the application never passed, which a
  memory-safe port cannot and must not reproduce (same policy as Q-4,
  D-029).
- **Pinned by** `tests/tests/xmldecl_unknown_diff.rs` (C-differential) and
  `crates/expat/src/tok/tests.rs` `q5` (port-only, Miri in CI).

## D-036 Repository renamed to `expat-parity` (2026-10-14)

- **Context.** Another project publishes a crate named `expat-rs` and uses the
  same repository name; the owner wanted a distinct name that states this
  project's aim (behaviour equal to libexpat, checked differentially).
- **Decision.** The owner renamed the GitHub repository from
  `chemicalpeace/expat-rs` to `chemicalpeace/expat-parity` on 2026-10-14.
  The repository object is the same (history, branches, pull requests and
  Actions runs unchanged); GitHub redirects the old web, git and API URLs.
  The display name in current documentation is `Expat-Parity`, and the
  `repository` metadata in `Cargo.toml` points at the new URL.
- **Unchanged on purpose.** Crate names (`expat`, `expat-oracle`,
  `expat-difftest`, `expat-bench`, `expat-fuzz`); the oracle hash salt
  `b"expat-rs-oracle!"` and the trace source name `"expat-rs"`, which are
  test inputs, not display names (changing them would change hash orders
  and recorded traces); the `EXPAT_RS_ORACLE_H` include guard; `LICENSE`
  and `NOTICE`; evidence files, generated output and CI logs, which keep
  the name they were recorded under; the historical text of D-003 and
  D-013.
- **Later change (2026-10-17, release preparation, PR #28).** At the
  owner's request the project's own attribution in `LICENSE`
  ("Copyright (c) 2026 Expat-Parity contributors") and the `NOTICE` title
  now use the new name; every contribution so far is the owner's. The
  upstream copyright lines and the MIT text are unchanged.
- **Risk.** The redirect stops working if a new repository named
  `expat-rs` is ever created under the same account.

## D-037 Design groundwork for the public API: in-callback position and internal `Sink` (module 12, 2026-10-14)

- **Purpose.** This entry prepares the design of the public API
  (module 12). It does not define that API, does not implement it, and
  does not establish position parity for callbacks in general. Evidence
  tags: *Verified* (measured in a temporary, uncommitted experiment, scope
  stated with each result), *Open* (not tested or not decided).

### 1. Position queried inside a callback: lazy update, copied cache

- **What C does.** *Verified (BOM experiment, XML-declaration handler
  only).* `XML_GetCurrentLineNumber64` and `XML_GetCurrentColumnNumber64`
  advance `m_position` from `m_positionPtr` to `m_eventPtr` with the
  encoding current at the call, so a query can change later positions.
  With a UTF-8 BOM and `encoding='ISO-8859-1'`, a query in the
  XML-declaration handler (called before `processXmlDecl` switches the
  encoding) changes the final column of `gen152` from 63 to 61 and the
  error column of `gen226` from 56 to 54; line, byte index, byte count
  and error code are unchanged.
- **Decision.** A position query from a callback runs the lazy position
  update at the moment of the query, with the encoding current at that
  moment, over the document bytes. The parser copies its position cache
  into the callback context before the callback and writes the advanced
  cache back to the parser after it. Positions are not updated before
  callbacks and not deferred to after them.
- **Evidence, each limited to its scope.**
  - *Verified (Context spike, start-element handler only):* 352/352 runs,
    10,672 position reads, equal to C. Not measured for any other handler.
  - *Verified (BOM experiment, XML-declaration handler only):* the port's
    getters called during a callback count nothing, because
    `Parser::call_processor` moves `Parser::buffer` out while the
    processors run; updating over the processor's document bytes gave C's
    values for `gen152` and `gen226`.
  - *Verified (BOM experiment, run-level results):* the experiment
    covered 7,980 runs: 1,140 documents (540 upstream vectors, plus two
    separate sets of 300 generated documents each, from seeds
    `0x5eed_7e47` and `0x5eed_0001`), each parsed under 7 option sets.
    In every run, a query was set up in the XML-declaration handler on
    both sides, and the port's `result` and `extend` lines equalled C's.
    A callback position was compared only in the 2,172 runs where that
    handler actually ran; the handler did not run in the other 5,808
    runs, so no callback position was compared in those runs. These are
    not 7,980 callback-position checks.
  - Not measured: an eager implementation. That it would differ from C
    is inferred from the finding above.

### 2. Internal `Sink`

- **Verified need.** *Verified (Context spike, code reading).* On
  entity-expansion paths the processors' `buf` holds the entity text,
  not the document, and `internal_entity_processor` takes no buffer,
  while positions are computed from `event_ptr` in the document. The
  document slice therefore needs its own path to the callback sites.
- **Feasibility shown at one site.** *Verified (Context spike,
  `call_start_element` only).* A crate-private `Sink` with a wrapper that
  borrows the handler and the document slice, built once in
  `call_processor`, compiled and passed the workspace tests; the public
  entry points kept `H: Handler`.
- **Decision.** The processors use a crate-private `Sink`; it is not part
  of the public API.
- **Not decided.** *Open.* Its final shape and names; the remaining
  handler call sites; external entity parsers; the `NoEvents` path of
  `add_binding`, which must never build a context; cost.

### 3. Separate decisions, not taken here

- **Stop and resume from a callback.** Stop/resume is outside this
  design. The relationship to the status checks described in D-023
  remains to be resolved. *Open.*
- **UTF-8 guarantee for callback strings (`XmlStr`).** Strings stay
  bytes until a guarantee is shown; D-002 fixes `XML_Char` as UTF-8, but
  no test asserts that every string the port hands to a handler is valid
  UTF-8. *Open.*
- **Allocation failure.** There is no `try_reserve` in `crates/expat`
  (*Verified*, code audit of main ad99115a); the tracker's `NoMemory`
  (D-030, D-034) is unchanged. The policy for a real allocator failure is
  *Open*.
- **Trace equality (D-010).** Whether in-callback position queries extend
  the current trace-equality definition is *Open*; D-010 is unchanged.
- **Public API and release.** Names, shape, v0.1 scope and any release
  need the owner's separate approval. *Open.*

## D-038 Public API, first slice: a parser without callbacks (module 12, 2026-10-14)

- **Scope.** The first public types, in `crates/expat/src/api.rs`,
  re-exported from the crate root: `Parser::new(salt: [u8; 16])` and
  `Parser::parse(&mut self, data: &[u8], is_final: bool) -> Result<(),
  Error>`, a wrapper around `parse::Parser` with the default encoding
  (`XML_ParserCreate(NULL)`), namespace processing off and no callbacks;
  `Error` with `code()`, `line()`, `column()` and `byte_index()`; and
  `ErrorCode`. The public API does not depend on the `internal-api`
  feature (D-006).
- **Salt.** The caller provides the salt; no entropy source is added in
  this slice.
- **Behaviour after an error or after the final call.** Every call is
  passed to the parser core and the wrapper keeps no state of its own, so
  the results are C's (D-023): a later call normally repeats the error, a
  call after the final one fails with `Finished`, and a call whose input
  the reparse-deferral heuristic does not scan returns `Ok(())` after an
  error, as `XML_Parse` returns `XML_STATUS_OK`. The position in an
  `Error` is read when the error is returned. Each read advances the
  position from `m_positionPtr` (which every call resets to its start),
  so after repeated failing calls the column grows with each read (for
  `<a></b>` and two further final calls: columns 5, 10, 15), as in a C
  program that reads the position after every failed call. The oracle's
  `buffer_run_with_error_positions` reads it at the same points, and T2
  and T3 compare the position of every failed call with it; the default
  `buffer_run` output is unchanged.
- **Error codes.** `ErrorCode` is `#[non_exhaustive]`, has one variant
  per libexpat 2.9.0 error code except `XML_ERROR_NONE` (44), and
  `to_c()` gives the C value. Both conversions with the parser's
  `XmlError` are `match`es without a wildcard. `XML_ERROR_NONE` is never
  returned as an error; an error status without a code, or a suspended
  status (only `XML_StopParser` suspends, and this API cannot call it),
  is returned as `UnexpectedState` without a panic.
- **Traits.** `Error` and `ErrorCode` implement `Debug`, `Clone`, `Copy`,
  `PartialEq`, `Eq` and `Hash`. `Display`, `std::error::Error` and the
  `XML_ErrorString` texts are outside this slice.
- **Outside this slice.** Callbacks, the `Sink` and in-callback position
  (D-037), stop/resume, an allocation-failure policy, encoding override
  and namespace options, and any release.
- **Verification.** The mapping is checked against the vendored
  `expat.h` (`api.rs` unit tests, with and without features). In
  `tests/tests/public_api_diff.rs` the public API is compared with the C
  oracle (`buffer_run_with_error_positions`) call by call: the result and
  error code of every call, and the line, column and byte index of every
  failed call. T2 feeds the 540 upstream vectors and 2 x 300 generated
  documents in one call, byte by byte and in random pieces (two splits
  per document); T3 covers a call after the final call, a final call
  after an error, a deferred call that returns `Ok(())` after an error,
  and random call sequences with calls after the end. In both, the first
  error's position is also compared with a C run that reads no position
  before it. This is equality on these inputs for `XML_Parse` with the
  default encoding, no namespaces and no callbacks, not a proof for all
  inputs. `crates/expat/tests/public_api.rs` uses only the public API
  and runs in CI with `internal-api` off (`cargo test -p expat`, with
  and without default features).

## D-039 Public API: error texts, `Display` and `std::error::Error` (module 12, slice 2, 2026-10-14)

- **Scope.** Added to the public API of D-038, nothing else changed:
  `ErrorCode::description(self) -> &'static str`, `Display` for
  `ErrorCode` and for `Error`, and `std::error::Error` for `Error` with
  the `std` feature.
- **Texts.** `description` is the text `XML_ErrorString` of the vendored
  libexpat 2.9.0 returns for the code's C value, as a `match` without a
  wildcard. The texts were taken from the oracle's `XML_ErrorString`
  output, not written by hand, and a differential test compares every
  code's text with it byte by byte. All 44 texts are ASCII.
- **`XML_ERROR_NONE` and other values.** `XML_ErrorString` returns `NULL`
  for `XML_ERROR_NONE` and for every value outside the enum (checked for
  0, -1, 45, 46, 1000, `INT_MAX`, `INT_MIN`). The public API cannot
  express any of them: `ErrorCode` has the codes 1 to 44 only, has no
  conversion from a C value, and no error is returned with
  `XML_ERROR_NONE` (D-038), so `description` is total and never empty.
- **`Display`.** `ErrorCode` writes its description. `Error` writes
  `<description> at line <line>, column <column>`, for example
  `mismatched tag at line 1, column 5`: the values of `Error::line`
  (from 1) and `Error::column` (from 0), as C's
  `XML_GetCurrentLineNumber` and `XML_GetCurrentColumnNumber` report
  them. The byte index is left out: it is an offset in the input rather
  than a place a reader looks up, it is `-1` when the parser has no
  current event, and `Error::byte_index` returns it. The format is part
  of the API from this slice on and is pinned by tests.
- **`std::error::Error`.** Implemented for `Error` only, under the `std`
  feature, without a source. `ErrorCode` is a code rather than an error
  that occurred, so it does not implement it. Without `std`, `Display`
  uses `core::fmt` only.
- **Oracle.** `oracle_error_string(int)` in `oracle_trace.c` calls the
  vendored `XML_ErrorString`; `expat_oracle::error_string` returns its
  bytes, or `None` for `NULL`, without assuming an encoding. It is used
  only by the test crate.
- **Verification.** `tests/tests/public_api_diff.rs`: 44 of 44 texts
  equal C's, `Display for ErrorCode` equals them, the `NULL` cases above,
  and `Display for Error` on five documents built from C's code, line and
  column. `crates/expat/src/api.rs` and
  `crates/expat/tests/public_api.rs` test the texts and formats with the
  `internal-api` feature off, with and without `std`; the
  `std::error::Error` test runs with `std` only.
- **Outside this slice.** Localised texts, a `source()` chain, `Display`
  details beyond line and column, and everything outside D-038's scope.

## D-040 Public API: encoding name and namespace separator options (module 12, slice 3, 2026-10-15)

- **Scope.** Added to the public API of D-038 and D-039:
  `Parser::with_options(salt: [u8; 16], options: Options) -> Parser` and
  `Options` (`#[non_exhaustive]`, `Debug`, `Clone`, `Default`,
  `PartialEq`, `Eq`, `Hash`) with `Options::new()`,
  `Options::encoding(self, name: &[u8]) -> Self` and
  `Options::namespace_separator(self, separator: u8) -> Self`.
  `Parser::new(salt)` is `with_options(salt, Options::default())`. The
  options go to `parse::Parser::new(encoding, ns_separator, salt)`, which
  already implements `XML_ParserCreate(encoding)` and
  `XML_ParserCreateNS(encoding, sep)`; the core is unchanged.
- **Encoding.** A raw byte name, not an enum, so every name C accepts can
  be given and an unknown name fails as in C (`XML_ERROR_UNKNOWN_ENCODING`
  in the first `XML_Parse`, line 1, column 0, byte index -1); this is also
  what a later unknown-encoding handler needs. The name is kept up to its
  first NUL, as C's `copyString` of the `encodingName` string keeps it;
  the empty name, given or left by a leading NUL, is not "no name" and is
  unknown. Names compare ignoring ASCII case, and the override replaces
  the encoding of the XML declaration, both as in C.
- **Separator.** `Option<u8>`: `None` is `XML_ParserCreate`, `Some(sep)`
  is `XML_ParserCreateNS(encoding, sep)` for every byte, `0` included
  (namespace processing on, no separator; never merged with `None`) and
  bytes from 0x80 up (C's `XML_Char` is `char`). With no callbacks the
  separator is visible only through `addBinding`'s check: a namespace name
  containing the separator is `XML_ERROR_SYNTAX` unless the separator is
  an RFC 3986 URI character; the comparison is with the namespace name's
  bytes in UTF-8, so separator 0xC3 rejects `u\xc3\xa9v` and 0xE9 does
  not.
- **C behaviour recorded with the oracle before testing it:** names with
  a NUL byte (`UTF-8\0junk` is UTF-8, `\0UTF-8` is unknown) and
  separators 0x80, 0xA9, 0xC3, 0xE9, 0xFF; the port matched C in every
  case.
- **Oracle.** `oracle_buffer_run` takes `const char *encoding, int ns, int
  ns_sep` instead of `int ns`, so namespace processing and the separator
  are separate and `Some(0)` reaches `XML_ParserCreateNS(enc, '\0')`. The
  name is passed with a NUL appended, so C reads it up to its first NUL.
  `expat_oracle::buffer_run_with(doc, ops, &BufferConfig, error_positions)`
  exposes it; `buffer_run` and `buffer_run_with_error_positions` keep their
  signatures and output (`ns` is `'|'`), checked by `s3_oracle_config`.
  `parse_trace` is unchanged.
- **Verification.** `tests/tests/public_api_diff.rs` (S3 section): the
  result and code of every call and the position of every error equal
  C's for 17 encoding names (known names in both cases, empty, unknown,
  with a NUL) on the upstream vectors, 300 generated documents and
  encoding documents (Latin-1, UTF-8 BOM, UTF-16LE/BE with and without
  BOM, declarations naming other encodings); for no namespace processing
  and 12 separators on namespace documents, the upstream vectors and 600
  generated documents; encodings with namespaces; calls after the end;
  each in one call and in random pieces. `Parser::new` equals
  `with_options(Options::default())` on every T2 document.
  `crates/expat/tests/public_api.rs` tests the options with
  `internal-api` off, with and without `std`.
- **Outside this slice.** `XML_SetEncoding`, the unknown-encoding handler
  (and Q-5, D-035), callbacks (and therefore expanded names and triplets),
  other parser settings.

## D-041 Public API: callbacks (module 12, slice 4, 2026-10-16)

- **Scope.** Added to the public API of D-038 to D-040: the trait
  `Handler`, the type `Events`, and
  `Parser::parse_with<H: Handler>(&mut self, handler: &mut H, data: &[u8],
  is_final: bool) -> Result<(), Error>`. The nine events are
  `start_element(name, attributes, specified)`, `end_element(name)`,
  `character_data(data)`, `processing_instruction(target, data)`,
  `comment(data)`, `start_cdata_section()`, `end_cdata_section()`,
  `start_namespace_decl(prefix, uri)` and `end_namespace_decl(prefix)`;
  every method has an empty default body. The core is unchanged: an
  adapter forwards the nine methods of the core's `parse::Handler`, and
  the core's `HandlerSet` is built from `H::EVENTS` with every other
  handler unset.
- **No context, no position in callbacks.** D-037 justifies a context
  parameter (and the Sink that copies the document slice into it) only
  for position queries inside a callback; with those deferred, a context
  would be a parameter without a contract. So the callbacks get only
  their data. When in-callback position (or `XML_StopParser`) is added,
  the callback signatures change: this is accepted as a breaking change
  in 0.x, or the feature arrives as a separate API; that choice is made
  then and recorded in its own decision.
- **`Events` semantics.** `Events` (`#[non_exhaustive]`, `Copy`, nine
  public `bool` fields, `const fn` builders named after the fields,
  `Events::ALL`, `Events::NONE`) says which C handler pointers are set.
  It is not only call filtering: libexpat skips the work done only for a
  set handler (a processing instruction or comment is copied to the temp
  pool only with its handler; an empty element updates the event pointer
  for its end only when both element handlers are set), so the mask can
  change allocations, a memory-limit result and positions. An empty
  method body is therefore not a `NULL` handler. The mask is the
  associated constant `Handler::EVENTS` (default `Events::ALL`, so a
  handler that implements a method without touching the constant gets its
  events); a constant cannot drift within a document the way a method
  returning the mask could. Each `parse_with` call sets the handlers of
  `H::EVENTS`; `parse` sets none, which is what it always did (it is
  `parse_with` with `Events::NONE`). The handler is passed to every call;
  `Parser` stays non-generic.
- **`&[u8]` data.** Names, values, text and namespace URIs are the UTF-8
  bytes libexpat produces (`XML_Char` is `char`, D-002), passed as `&[u8]`
  without validation or copying; a C `NULL` (default namespace prefix,
  undeclared default namespace URI) is `None`. `&str` would need a UTF-8
  check per event and a decision about character data split inside a
  character, so it is left to a later slice. `specified` is the number of
  attributes given in the tag (C's `XML_GetSpecifiedAttributeCount` / 2);
  they come first in `attributes`, the DTD defaults after them.
- **Not tested, documented as such.** Changing the events (the handler
  type) between the calls of one document, or mixing `parse` and
  `parse_with`, is allowed and corresponds to changing handlers between
  `XML_Parse` calls in C, but the oracle sets its mask once per document,
  so it is not compared. Where character data is split is not compared
  either: the trace format coalesces adjacent `XML_CharacterDataHandler`
  calls on both sides. The position after a successful call is not
  observable in the public API (only an `Error` carries a position), so
  `result ok` lines are compared without it; the core-level mask matrix
  of PR #25 compares it.
- **Oracle.** `parse_trace` read `ParseOptions::ns_separator == Some(0)`
  as no namespace processing (the C option used `0` for "none"). The C
  option now uses `-1` for "none", so `Some(0)` is
  `XML_ParserCreateNS(enc, '\0')`, as `buffer_run_with` already does
  (D-040). No existing test used `Some(0)` with `parse_trace`; the traces
  for `None` and every other separator are unchanged. The port's trace
  adapter always created a namespace parser for `Some(0)`; it now equals
  C on T2 with separator NUL.
- **Verification.** `tests/tests/public_callbacks_diff.rs`: the public
  trace adapter (`tests/src/public.rs`, one handler type per mask)
  against `parse_trace` with the PR #25 handler mask, every event line,
  the result, the error code and the position of every error equal:
  T2 (540 upstream vectors, 600 generated documents) plus 24 event
  documents under `ALL`, `NONE` and each event alone, in one call, byte by
  byte, and in 7- and 64-byte chunks (4 x 12,804 runs); the S3 matrix,
  namespaces off, separator `|` and separator NUL, each with nine encoding
  settings (none, UTF-8, utf-16, UTF-16LE, UTF-16BE, iso-8859-1,
  US-ASCII, empty, KOI8-R) on T2, the event documents and 19 encoding
  documents, in one call and in 7-byte chunks (3 x 234,234 runs);
  `parse` equals `parse_with` with `Events::NONE` call by call on T2;
  the oracle's NUL separator; a sensitivity check (a wrong mask is
  detected). `crates/expat/tests/public_callbacks.rs` and the doctests
  test the API with `internal-api` off, with and without `std`.
- **Outside this slice.** Position, byte count and input context in
  callbacks, a context parameter, the Sink, `XML_StopParser` /
  `XML_ResumeParser`, the XML declaration, doctype, DTD declaration,
  skipped entity, external entity and not-standalone callbacks, the
  default handler, the unknown-encoding handler (and Q-5, D-035),
  namespace triplets, `&str` data.

## D-042 Re-target the port and the oracle to libexpat 2.10.0 (CVE-2026-115506, 2026-11-13)

- **Decision.** The frozen target of D-001 moves from 2.9.0 to
  **libexpat 2.10.0** (tag `R_2_10_0`, commit
  `a70841d9ffa64ddde29ab824ed6305035ebe4c47`). The vendored C oracle is
  re-vendored byte for byte (its own commit, `scripts/verify-vendor.sh`),
  and the port follows every 2.10.0 change that is observable through
  the differential harness. D-001's scoring and scope are unchanged.
- **Why.** 2.10.0 fixes CVE-2026-115506 (billion-laughs variants, #1433,
  #1436, #1439, #1442; issue #1438): 2.9.0 noticed an amplification attack
  only after expanding up to 100 times the input, which costs the port
  about 3.7 s of CPU per MiB of crafted input. The fix changes the
  accounting counters at a breach, so it cannot be ported against a
  frozen 2.9.0 oracle without a permanent divergence.
- **What the port follows.**
  - Precomputed entity expansion sizes (`parse/expansion`, eb525ded,
    56192280): on the first expansion of an internal entity its expanded
    size and that of every entity it references is computed by an
    iterative depth-first search (tracked stack of one pointer per table
    entry, cycle marks, overflow = breach), skipping CDATA sections,
    comments and PIs in entity text; `processEntity` refuses the
    reference before opening it when
    `accountingCurrentAmplificationTolerated(root, expandedSize)` fails.
    The amplification factor is computed with float additions
    (`(float)direct + ((float)indirect + (float)extra)`) as in 2.10.0.
  - `XML_ROLE_ENTITY_VALUE` returns a `callStoreEntityValue` error before
    the entity gets its text and before the entity declaration handler
    runs (#1415, b34f62d5, b068d5a0).
  - `externalEntityInitProcessor2` stays in place on an empty input,
    final or not (#1444; the final case changes only the event pointer).
  - `storeAtts` counts in `size_t` and refuses counts above `INT_MAX`
    with NO_MEMORY (#1450).
  - C structure sizes: `ENTITY` (96 bytes on LP64), `MALLOC_TRACKER` (+1
    `size_t`), the parser structure (1112 on LP64) and the new
    `ENTITY_ANALYSIS_TASK`, all compared with the C compiler by
    `tracker_sizes.rs`.
- **Not ported (no observable effect in the port).** `XML_ParserReset`
  changes (#1431: the port has no reset); `XML_Parse` argument and
  in-handler check order, the `XML_CONTEXT_BYTES == 0` branch and the
  `nLeftOver > INT_MAX` check (#1457, #1459, #1461: the port cannot be
  re-entered from a handler and is built with 1024 context bytes);
  re-checks of a handler that was reset during a callback (#1437 start
  doctype, #1467 character data: the port's handler set cannot change
  during a parse); `finalBuffer` initialisation (#1452: the port's field
  is initialised); `getAtts`/`XmlGetAttributes` in `size_t` (#1463: the
  port's tokenizer already counts in `usize`); the entity-scan debug
  output and the depth statistics it updates (#1436, `m_entity_stats`,
  only printed with `EXPAT_ENTITY_DEBUG`); type-only changes (`bool` for
  `isCdata`/`isId`/`needSep`, `size_t` `textLen`/`processed`).
- **Consequences.** The port is "libexpat 2.10.0" in the README, the
  crate docs and STATE; earlier REPORT.md figures and line numbers in
  older decisions refer to 2.9.0. `tests/vectors/upstream.traces.jsonl`
  is regenerated (three vectors lose the entity declaration of a failed
  value). Tests that pinned 2.9.0-only C behaviour were updated:
  `amplification_diff::default_limits_match_c` (the counters now stay
  below the threshold), `external_parser_diff` pin
  `sub-pe-in-entity-value-charref`, `tracker_stages` (2.10.0 line
  numbers; refused entity values are no longer reported), and
  `cve_2_10_0` (the pin of the vulnerable behaviour is now
  `cve_2026_115506_rejected_at_the_reference`). The 2.10.0 value of
  `parser_struct` with a 4-byte `unsigned long` (1080) is computed, not
  yet measured on Windows CI.

## D-043 Start tags reuse parser-owned buffers (2026-11-13)

- **Decision.** `storeAtts` builds the attribute list in buffers the
  parser keeps from tag to tag (`AppAtts`: one byte buffer for names and
  values with ranges per attribute, and a scratch buffer for a
  normalised value), the counterpart of C's `m_atts` and `m_tempPool`.
  The element type's default attributes and `defaultAttForName` are read
  in place rather than cloned. Closed tags go to a free list (C:
  `m_freeTagList`) and the next start tags reuse their name buffers;
  empty-element tags reuse one name buffer. The start handler receives
  up to 16 attributes from a stack array, more from a `Vec`.
  `siphash24` is computed in one pass instead of through the incremental
  hasher.
- **Why.** `perf` on the `benches/filc` corpus (REPORT.md "Benchmarks")
  attributed about 13 % of samples to `malloc`/`free`, most of them from
  per-attribute and per-element allocations in `storeAtts`, which C does
  not make.
- **Parity.** Only Rust heap use changes. The tracker still records every
  C allocation at the same point and with the same size, handler calls
  and their arguments are the same, and SipHash keeps its key, salt and
  values, so the hash tables' slot order is unchanged.
- **UTF-8 shortcut.** Names and reference-free attribute values of input
  whose encoding is already UTF-8 (`isUtf8`: UTF-8 and US-ASCII) are
  copied instead of passed through the 64-byte conversion loop
  (`to_utf8_token_into`). These bytes come from tokens the scanner
  accepted, so they are whole characters and `utf8_toUtf8` would copy
  them unchanged; debug builds compare the copy with the conversion.

## D-044 Byte tables are indexed by variant (2026-11-14)

- **Decision.** `Table::entries` reads the 256-entry table from a static
  array indexed by the variant's discriminant (`#[repr(u8)]`, in the order
  of `Table::ALL`) instead of a `match`. `Table::byte_type`, the
  encodings' `table()` and their `byte_type` are `#[inline(always)]`, so
  `BYTE_TYPE` in the scanner is one table load and one byte load, as with
  C's `((const struct normal_encoding *)enc)->type[(unsigned char)*p]`.
- **Why.** `perf` on the `benches/filc` corpus attributed about 9 % of
  samples to `byte_type`, most of it the per-variant branch that picked the
  table for every byte.
- **Parity.** The tables and their contents are unchanged; a unit test
  checks that each variant maps to the same table as before. No unsafe
  code is added.
- **Measured.** On one aarch64 VM against libexpat 2.10.0 built with
  clang -O2, the slower of the two port builds moved from 0.70–1.00x to
  0.71–1.10x of C across 20 cases; the median gain was 7.7 % for the
  release build and 4.2 % with fat LTO. UTF-16 input with handlers was
  about 4 % slower in the release build and within noise with LTO.

## D-045 Lookup cache in front of the hash table (2026-11-14)

- **Decision.** Each `HashTable` keeps a 64-entry direct-mapped cache of
  entry ids, indexed by a cheap mix of the key's length and first and last
  bytes. `find` and `lookup_or_insert` check it first and confirm a hit by
  comparing the whole key; a miss falls through to the C-compatible
  SipHash probe and fills the cache. `clear` empties it.
- **Why.** `perf` on `plain-large` attributed about 28 % of samples to the
  hash path (`siphash24`, `AttributeId` lookup, `ElementType` find). The
  same few attribute and element names are looked up for every start tag,
  and each lookup recomputed SipHash.
- **Parity.** Keys are unique and an `EntryId` stays valid until `clear`,
  so a confirmed hit is the entry the probe would return; debug builds
  assert this on every hit. Slot layout, table sizes, iteration order and
  heap accounting are unchanged, so the tracker tests still match C. The
  cache index is not keyed by the salt, but a collision only costs a miss;
  it cannot lengthen a probe sequence.
- **Measured.** On one aarch64 VM against libexpat 2.10.0 built with
  clang -O2, the slower of the two port builds moved from 0.72–1.11x to
  0.76–1.22x of C across 20 cases; the median gain was 6.5 % for the
  release build and 8.4 % with fat LTO, and 11–22 % on `plain-large`.

## D-046 Amplification check without a division when nothing was expanded (2026-11-14)

- **Decision.** `Accounting::amplification_tolerated` returns `true`
  without computing the factor when no indirect bytes are counted or
  asked about, the direct count is not zero and the maximum factor is at
  least 1.0. `diff_tolerated` is marked `#[inline]`.
- **Why.** Once a document passes the 8 MiB activation threshold, every
  token computed `(direct + indirect) / direct` in `float`. With no
  indirect bytes this is `d / d`, which is exactly 1.0 in IEEE arithmetic
  for any non-zero `d`, so the comparison with a maximum of at least 1.0
  is always true. The maximum condition keeps the shortcut exact for an
  `Accounting` built directly with a smaller or NaN maximum (the setter
  refuses those).
- **Parity.** The result is the same as the division for every input;
  `direct_only_amplification_matches_division` checks it for large,
  boundary and `u64::MAX` counts and for maxima of 1.0, 100.0, 0.5 and
  NaN.
- **Measured.** Small: on one aarch64 VM the median gain was 1.3 % for the
  release build and none with fat LTO (2 rounds of 5 runs, within noise),
  up to 7 % on `plain-large` without handlers. UTF-16 input with handlers
  measured 7-14 % slower in the release build in the same run; the change
  only removes work from the check, and between two runs of the same builds
  single cells moved by up to about 9 %, so this is read as noise. The
  slower port build measured 0.68x-1.24x of C (REPORT.md "Benchmarks").

## D-047 C interface, slice 1 (module 13) (2026-11-14)

- **Decision.** New crate `crates/expat-capi` (`staticlib`, `cdylib`,
  `rlib`; not published) exports a first part of `expat.h` under the
  libexpat names: `XML_ParserCreate`, `XML_ParserCreateNS`,
  `XML_ParserFree`, `XML_SetUserData`, `XML_UseParserAsHandlerArg`, the
  setters of the nine handlers of `expat::Events` (and the three pair
  setters), `XML_Parse`, `XML_GetErrorCode`, `XML_ErrorString`,
  `XML_GetCurrentLineNumber`, `XML_GetCurrentColumnNumber`,
  `XML_GetCurrentByteIndex` (and their 64-bit forms),
  `XML_GetSpecifiedAttributeCount`, `XML_ExpatVersion` and
  `XML_ExpatVersionInfo`. `XML_Char` is `char` and `XML_Size` /
  `XML_Index` are `unsigned long` / `long`, the vendored header's
  defaults. Functions not in this list are absent, so a program that needs
  one fails to link.
- **Public API additions in `expat`** needed by the interface:
  `Parser::parse_with_events` (the events of a call given at run time,
  since C sets each handler pointer separately; `parse_with` calls it with
  `H::EVENTS`), `Parser::current_line`, `current_column` and
  `current_byte_index` (the position between calls), and
  `ErrorCode::from_c`.
- **Handle layout.** `XML_ParserStruct` is `#[repr(C)]` with the user data
  first, because `expat.h` defines `XML_GetUserData(parser)` as
  `(*(void **)(parser))`. Everything a handler can reach through the
  handle while `XML_Parse` runs is a `Cell`; the parser and scratch
  buffers sit in an `UnsafeCell` that only `XML_Parse` and the position
  functions borrow, guarded by a `busy` flag. `XML_Parse` and
  `XML_ParserFree` from inside a handler are refused, as in libexpat
  2.10.0; the position functions return 0, 0 and -1 there (libexpat
  returns the event's position, which the public API does not expose
  yet). The handler set is read when `XML_Parse` starts.
- **Strings.** Names, attribute values, processing instruction parts,
  comments and namespace prefixes and URIs are copied into a reused buffer
  with a terminating NUL (XML text cannot contain NUL); character data is
  passed as pointer and length without a copy.
- **Salt.** From the standard library's `RandomState` keys, which are
  seeded from the operating system (libexpat uses its own entropy
  sources).
- **Verification.** `scripts/capi-check.sh` builds
  `crates/expat-capi/tests/c/trace.c` once against the vendored libexpat
  and once against the static library and requires identical output on
  the 540 upstream vectors and `handwritten-rich.xml`, each in 12 runs
  (whole, 1-byte and 7-byte pieces; with and without namespace
  processing; with all handlers and with none): events with their
  strings, `XML_GetSpecifiedAttributeCount` in the start handler, status
  and error code of every `XML_Parse` call, position after every call, and
  the error text. A deliberate change of the specified count is caught.
  Unit tests in `src/tests.rs` cover handler wiring, user data and the
  parser as handler argument, calls from inside a handler and argument
  checks; CI runs them under Miri. The check and Miri run in CI (Linux).
- **Not in this slice.** Every other `expat.h` function (buffer API,
  stop/resume, default and DTD handlers, external entities, encodings
  handler, memory suite, reset, billion-laughs setters, hash salt
  setters), positions inside handlers, `XML_UNICODE` builds, a generated
  symbol map or a shared-library version script.

## D-048 Event positions (module 13, slice 2a) (2026-11-14)

- **Decision.** A handler can be told the position of each event before
  the event: `Events::position` (off in `Events::ALL` and `Events::NONE`)
  and `Handler::position(line, column, byte_index)`, with the values
  `XML_GetCurrentLineNumber`, `XML_GetCurrentColumnNumber` and
  `XML_GetCurrentByteIndex` return inside that event's C handler. The
  parser core reports it through `HandlerSet::event_position` before each
  of the nine events of `Events`.
- **Counting.** The line and column are counted from the previous event
  of the same call (`located`), or from `m_positionPtr` and `m_position`
  for the first one, which is what libexpat computes when the
  application asks at every event. `m_position` and `m_positionPtr` are
  not changed, so the position after the call is the same with and
  without event positions. The two can differ from libexpat only when the
  application asks at some events and not at others and a carriage return
  and the line feed after it fall on either side of an event boundary.
- **Input buffer.** The input buffer is an `Arc<Vec<u8>>`: the processors
  read it through their own handle while the event position reads it
  through the parser. It is only written between parses, when the parser
  holds the only handle, so `Arc::make_mut` does not copy.
- **C interface.** `expat-capi` turns `Events::position` on whenever any
  handler is set, since it cannot know whether a handler will ask, and
  answers the position functions from the last reported event while
  `XML_Parse` runs. This removes the first gap listed in D-047.
- **Cost.** Off by default for the Rust API. With it on, every byte up to
  each event is counted once more. Not measured yet.
- **Verification.** `scripts/capi-check.sh` adds a third run to each
  configuration in which every handler prints its event's position: 541
  documents x 18 runs, output equal to libexpat. A deliberate change of
  the reported column is caught.

## D-049 Buffer functions (module 13, slice 2b) (2026-11-14)

- **Decision.** The public API gets the buffer functions of libexpat:
  `Parser::buffer(len)` (`XML_GetBuffer`) returns space for `len` bytes
  in the parser's own buffer, and `Parser::parse_buffer`,
  `parse_buffer_with` and `parse_buffer_with_events` (`XML_ParseBuffer`)
  parse the first `len` bytes written there. `Parser::error_code`
  (`XML_GetErrorCode`) returns the code the last call left. The C
  interface exports `XML_GetBuffer` and `XML_ParseBuffer` over them.
- **Lengths.** The Rust functions take `usize`; a length above
  `i32::MAX` is passed to the core as -1, which it refuses as C refuses a
  negative length (`XML_ERROR_NO_MEMORY` for the buffer request,
  `XML_ERROR_INVALID_ARGUMENT` for the parse).
- **Core.** `get_buffer` is split into `reserve_buffer` (the work and the
  error codes) and `buffer_space` (the slice), so the public function can
  return either a slice or an error without holding a borrow across both.
- **Error code in the C interface.** After every parsing call
  (`XML_Parse`, `XML_ParseBuffer`) the stored error code is the one the
  parser left, so a successful call clears it, as `callProcessor` does in
  libexpat. A failed `XML_GetBuffer` sets it; a successful one leaves it.
- **Verification.** `scripts/capi-check.sh` feeds every configuration
  once through `XML_Parse` and once through `XML_GetBuffer` and
  `XML_ParseBuffer` (541 documents x 36 runs), and checks the error cases
  (no buffer, negative and too long lengths, after the final piece, from
  inside a handler, 3000 small requests that move and grow the buffer):
  output equal to libexpat. Unit tests cover the same cases for the Rust
  API and, under Miri in CI, the C functions.

## D-050 Stop and resume (module 13, slice 3) (2026-11-14)

- **Decision.** The parsing state (`m_parsingStatus.parsing`) moves into
  a shared `parse::Control` (an `Arc` holding an atomic byte), so that a
  handler can change it while the parser is borrowed by the running call.
  The public API gets `Parser::stopper()`, which returns a `Stopper`
  (`XML_StopParser`), and `Parser::is_suspended`, `resume`, `resume_with`
  and `resume_with_events` (`XML_ResumeParser`). The C interface exports
  `XML_StopParser` and `XML_ResumeParser` and returns
  `XML_STATUS_SUSPENDED` from the parsing calls.
- **Core.** `Control::stop` is `XML_StopParser` without the error code,
  including the `XML_ERROR_SUSPEND_PE` check for external parameter
  entity parsers. `Parser::resume_parser` is `XML_ResumeParser`. The
  processors already checked the parsing state after each handler as C
  does; they now read it through `Control`. The event position count
  (D-048) starts again at each resume, since C keeps `m_positionPtr`
  there and its position can be ahead of the event.
- **Public result.** A suspended call returns `Ok(())`, and
  `is_suspended` reports the suspension, instead of a new return type.
  This keeps the signatures of `parse` and the buffer functions; a caller
  only sees a suspension after creating a `Stopper`. A refused stop
  returns its `ErrorCode` and, unlike C, does not change
  `Parser::error_code`; the C interface stores it as libexpat does.
- **Threads.** The state is atomic (relaxed), so a `Stopper` is `Send`
  and `Sync`. A stop from another thread is memory-safe, but when it takes
  effect is unspecified; libexpat parsers are not thread-safe either.
- **Verification.** `scripts/capi-check.sh` adds runs that stop the parser
  from the handlers (suspended at every event, at every third event,
  aborted at the fifth), resume after each suspension and try to parse
  while suspended (541 documents x 48 runs in total), and checks the
  error cases (before the start, twice, from inside a handler, outside a
  handler, after the final piece, a stop without resume while suspended):
  output equal to libexpat. Unit tests cover the Rust API and the C
  functions.

## D-051 Default handler (module 13, slice 4) (2026-11-14)

- **Decision.** The parser core reports `reportDefault` at every place
  libexpat does: in content (character data, newlines, references,
  tags, character references, CDATA section markers, trailing `]` and
  carriage return), in CDATA sections, in the prolog and the document
  type declaration (`handleDefault`, cleared by each declaration
  handler under the same conditions as in `doProlog`), in the XML and
  text declarations, in ignored sections, in the epilog, and for
  processing instructions and comments without their handler. The
  public API gets `Events::default_data`, `Events::expand_internal_entities`
  and `Handler::default_data`; the C interface exports
  `XML_SetDefaultHandler` and `XML_SetDefaultHandlerExpand`.
- **Expansion.** `Events::expand_internal_entities` is libexpat's
  `m_defaultExpandInternalEntities`, kept separate from the handler
  because `XML_SetDefaultHandler(parser, NULL)` also turns expansion off.
  Without expansion, a reference to an internal general entity in
  content goes to the skipped entity handler, or else the default
  handler, as written. Both `Events::ALL` and `Events::NONE` leave the
  default handler off and expansion on, so existing callers see no
  change.
- **Text.** The text is converted to UTF-8 through the 1024-byte data
  buffer as in `reportDefault`, with the event pointers moved after
  each piece; line ends are not normalised.
- **Not done.** `XML_DefaultCurrent` needs a handler to call the parser
  and is left out of this slice.
- **Verification.** `scripts/capi-check.sh` adds four handler sets with
  the default handler (alone with positions; beside every handler with
  expansion; beside the element and comment handlers with positions;
  set to `NULL` beside every handler) and the default handler alone
  suspended at every event: 541 documents x 98 runs, output equal to
  libexpat. The oracle's handler mask gets two bits for the default
  handler, with and without expansion, and `handler_mask_diff.rs` adds
  11 masks with them (beside the full set, which covers the
  declaration handlers, and beside random sets) and two documents with
  every declaration kind, compared with libexpat on the T2 corpus,
  whole and in pieces, with parameter entity parsing and external
  entity parsers. Unit tests cover the Rust API.

## D-052 `XML_DefaultCurrent` (module 13, slice 5) (2026-11-14)

- **Decision.** `XML_DefaultCurrent` is called from inside a handler, so
  the parser cannot be borrowed again to run `reportDefault`. Instead
  the core passes the text of each event before its handler runs
  (`HandlerSet::event_text`, `Handler::event_text`), in the pieces
  `reportDefault` would pass: the innermost open internal entity's
  event as it is, or else the document's event, converted to UTF-8
  through the 1024-byte data buffer when the encoding is not UTF-8. The
  C interface asks for it while a default handler is set, keeps a copy,
  and passes it to the default handler when `XML_DefaultCurrent` is
  called.
- **Moved event pointer.** When it converts, `reportDefault` leaves
  `m_eventPtr` at the end of the event, so a later handler of the same
  event (the start element handler after the namespace declaration
  handlers) gets empty text and the end position. `XML_DefaultCurrent`
  records the call on the parser's shared control
  (`Stopper::mark_default_current`); before the next event is reported,
  and when the parse call returns, the core moves its event pointer to
  the end if it is still at the event whose text it passed.
- **Empty text.** The C interface now calls a length-taking handler
  once with length 0 for empty text, as libexpat does (the end element
  event of an empty element).
- **Difference.** Inside the default handler that `XML_DefaultCurrent`
  calls, the position of a piece after the first (an event of more than
  1024 bytes of UTF-8 in a document not in UTF-8) is the position of the
  event, where libexpat moves it with each piece.
- **Verification.** `scripts/capi-check.sh` adds two handler sets with
  every handler and the default handler, without and with expansion,
  where each handler calls `XML_DefaultCurrent` (the second also prints
  positions, except inside that call), and a call outside a handler:
  541 documents x 122 runs, output equal to libexpat. A unit test and a
  doc example cover `Handler::event_text`.

## D-053 Declaration handlers (module 13, slice 6) (2026-11-14)

- **Decision.** The core already reported the XML declaration, the
  document type declaration, entity, unparsed entity, notation, element
  type and attribute-list declarations, and skipped entities. The public
  `Handler` gets one method for each (`xml_decl` to `skipped_entity`)
  and `Events` one flag for each; `Events::ALL` turns them on.
  `standalone` is `Option<bool>` (C's -1, 0, 1) and the content model is
  the core's `ContentModel`, now public with `ContentNode`,
  `ContentType` and `ContentQuant`.
- **Base.** `Parser::set_base` copies the base into the DTD's string
  pool as `XML_SetBase` does (`poolCopyString`), so it counts towards
  the memory limit; a failed copy returns `ErrorCode::NoMemory` and
  leaves the base and `error_code` unchanged. `Parser::base` returns it.
- **Positions and event text.** Each declaration event now reports its
  position and, for `XML_DefaultCurrent`, its text before its handler
  runs, like the other events: the declaration handlers were called
  without them, so inside them the position functions returned the
  previous event's position.
- **C interface.** `XML_SetXmlDeclHandler`,
  `XML_SetStartDoctypeDeclHandler`, `XML_SetEndDoctypeDeclHandler`,
  `XML_SetDoctypeDeclHandler`, `XML_SetEntityDeclHandler`,
  `XML_SetUnparsedEntityDeclHandler`, `XML_SetNotationDeclHandler`,
  `XML_SetElementDeclHandler`, `XML_SetAttlistDeclHandler`,
  `XML_SetSkippedEntityHandler`, `XML_FreeContentModel`, `XML_SetBase`
  and `XML_GetBase`. The element declaration handler receives the model
  as one array of `XML_Content` in libexpat's layout (node 0 the root,
  each node's children contiguous); the parser keeps it until
  `XML_FreeContentModel` or `XML_ParserFree`.
- **Differences.** `XML_SetBase` from inside a handler returns
  `XML_STATUS_ERROR` and does nothing; `XML_MemFree` is not provided;
  the entity value is NUL-terminated.
- **Verification.** `scripts/capi-check.sh` adds three handler sets: the
  declaration handlers with the element and character data handlers and
  positions (unparsed entities then reach the entity declaration
  handler); every handler with the default handler and a base; and the
  declaration handlers with the default handler expanded and
  `XML_DefaultCurrent` called from each handler; plus the declaration
  handlers suspended at every event and the error cases of
  `XML_SetBase` and `XML_GetBase`: 541 documents x 160 runs (86560),
  output equal to libexpat. Unit tests cover the new `Events` flags.

## D-054 Parser settings, reset and memory functions (module 13, slice 7) (2026-11-14)

- **Decision.** The public `Parser` gets the settings libexpat has
  (`set_salt`, `set_encoding`, `set_return_ns_triplet`,
  `use_foreign_dtd`, `set_param_entity_parsing`, the billion laughs and
  allocation tracker limits, `set_reparse_deferral_enabled`, each with a
  getter), `parsing_status`, `is_final_buffer` and `reset`. The settings
  libexpat refuses while a parse has started and not finished
  (`parserBusy`) are refused in the same states; that includes the state
  after an error.
- **Settings from inside a handler.** A handler cannot borrow the
  parser. The limits and reparse deferral are left on the shared control
  (`Stopper::set_*`, atomics) and applied before the next token, before
  each event and at the end of each call; the allocation tracker also
  applies them before each allocation check, so they take effect where
  libexpat's do. A base set from inside a handler is asked for with
  `Handler::take_base` before the base is next used (each token of the
  document type declaration, each event, the end of each call). The C
  interface uses both for `XML_SetBase` and the limit setters called from
  handlers, and keeps its own copy of each setting for the getters.
- **Reset.** `Parser::reset` builds a new parser and keeps what
  `XML_ParserReset` keeps: the namespace setting and separator,
  `XML_SetReturnNSTriplet`, both kinds of limits, and the shared control,
  so `Stopper` handles stay valid. The allocation tracker gains
  `bytesAllocatedWhenLastReset`: the limit applies to what is counted
  after the reset, as in C. The count after a reset can be higher than
  C's, which reuses its buffers and tables.
- **Memory handed to the program.** A content model is now one block
  from the parser's `malloc` in libexpat's layout, so
  `XML_FreeContentModel` and `XML_MemFree` both free it and the parser
  no longer keeps it. `XML_ParserCreate_MM` uses the suite for this
  memory and for `XML_MemMalloc`, `XML_MemRealloc` and `XML_MemFree`
  only.
- **C interface.** Adds `XML_ParserReset`, `XML_ParserCreate_MM`,
  `XML_SetEncoding`, `XML_SetHashSalt`, `XML_SetHashSalt16Bytes`,
  `XML_SetReturnNSTriplet`, `XML_UseForeignDTD`,
  `XML_SetParamEntityParsing`, the four limit setters,
  `XML_SetReparseDeferralEnabled`, the six property functions,
  `XML_GetParsingStatus`, `XML_MemMalloc`, `XML_MemRealloc`,
  `XML_MemFree` and `XML_GetFeatureList`, and `XML_SetBase` from inside a
  handler. Still missing: external entities,
  `XML_SetNotStandaloneHandler`, `XML_SetUnknownEncodingHandler`,
  `XML_GetCurrentByteCount`, `XML_GetIdAttributeIndex`,
  `XML_GetInputContext`.
- **Verification.** `scripts/capi-check.sh` adds handler sets 12 to 17
  (parameter entity parsing always with a foreign DTD, and unless
  standalone; namespace triplets with an encoding set; a new base and the
  parsing status at every event; the billion laughs and the allocation
  tracker limits lowered from the first handler), a parse after
  `XML_ParserReset` per document, and the error cases of the setters,
  the properties, the feature list, the memory functions and
  `XML_ParserCreate_MM`: 541 documents x 234 runs (126594), output equal
  to libexpat. Doc examples cover `reset`, `set_encoding`,
  `set_return_ns_triplet`, the limits and `Handler::take_base`.

## D-055 External entities in the public API and the C interface (module 13, slice 8) (2026-11-14)

- **Decision.** `Events` gains `external_entity_ref` and `not_standalone`,
  off in both `ALL` and `NONE` because the handler's answer decides
  whether the parse goes on. `Handler::external_entity_ref` receives an
  `ExternalEntities`, whose `create(context, encoding)` returns an
  `ExternalParser` (`XML_ExternalEntityParserCreate`); it dereferences to
  `Parser`, and dropping it is `XML_ParserFree`, which hands the state it
  shares with the document's parser back (D-032). The default refuses, as
  a C handler returning `XML_STATUS_ERROR` does. `Handler::not_standalone`
  defaults to going on. `Parser::reset` now returns `bool`, `false` for an
  external entity parser, which `XML_ParserReset` refuses.
- **Lifetime.** The external entity parser borrows the document's parser,
  so it cannot outlive the handler call. The core already worked this way
  (`parse::ExternalEntities`, D-032); the public types wrap it without
  new unsafe code in `expat`.
- **C interface.** `XML_SetExternalEntityRefHandler`,
  `XML_SetExternalEntityRefHandlerArg`, `XML_ExternalEntityParserCreate`
  and `XML_SetNotStandaloneHandler`. While the reference handler runs, the
  parser keeps a pointer to its `ExternalEntities`;
  `XML_ExternalEntityParserCreate` creates the child from it and erases the
  borrow's lifetime. The child is dropped by `XML_ParserFree` or, if the
  handler did not free it, when the handler returns; the handle then stays
  valid but its parsing calls fail with `XML_ERROR_FINISHED`. Outside the
  handler, and for a second child while one is open, the function returns
  `NULL`. libexpat allows both and keeps a child usable after the handler;
  this is documented as a difference. The child copies the handlers, the
  user data, the handler argument rule, the reference handler argument,
  the memory functions and the recorded settings, as in libexpat.
- **Verification.** `scripts/capi-check.sh` adds handler sets 18 and 19
  (reference handler printing its arguments, creating the child, parsing a
  fixed text, freeing it in the handler or after the parse; refusals and
  malformed entity text in set 19; not-standalone handler accepting or
  refusing; parameter entity parsing always or unless standalone; fixed
  hash salt so that the context string's order is reproducible) on every
  document and on six documents with external entities: 541 documents x
  258 runs plus 48 (139626), output equal to libexpat 2.10.0.

## D-056 In-handler queries: input context, byte count, ID attribute index (module 13, slice 9) (2026-11-14)

- **Decision.** As for positions (D-048), the parser reports what a C
  handler would ask for before the event, when asked to: `Events` gains
  `input_context` and `id_attribute`, off in both `ALL` and `NONE`.
  `Handler::input_context(buffer, offset, byte_count)` receives the input
  buffer up to `m_bufferEnd`, the event's offset in it (`None` where
  `XML_GetInputContext` returns `NULL`) and `XML_GetCurrentByteCount`.
  `Handler::id_attribute(index)` is called before each start element
  event with the index of the `ID` attribute among the attribute pairs
  (libexpat's index divided by two), `None` for -1. Between calls,
  `Parser::current_byte_count` and `Parser::input_context` return the same
  values from the parser state.
- **C interface.** `XML_GetCurrentByteCount`, `XML_GetCurrentByteCount64`,
  `XML_GetInputContext`, `XML_GetInputContext64` and
  `XML_GetIdAttributeIndex`. Inside a handler they answer from the values
  reported before the event; the buffer pointer stays valid during the
  handler because the input buffer is only written between parsing calls.
  The C interface asks for the input context whenever any handler is set,
  and for the ID index whenever a start element handler is set.
- **Uninitialised value in libexpat.** libexpat 2.10.0 does not
  initialise `m_idAttIndex` in `parserCreate` or `parserInit`, so
  `XML_GetIdAttributeIndex` before the first start tag of a new parser
  returns whatever the allocator left there, and after `XML_ParserReset`
  the value from the previous document. The C interface returns -1 in
  both cases; this is documented as a difference, and the comparison
  prints the index only after a start element handler has run.
- **Verification.** `scripts/capi-check.sh` adds handler set 20 (content
  handlers, declaration handlers and the default handler; every handler
  and every parsing call prints the byte count and input context through
  both forms of each function, up to 16 bytes before the event, the
  event's bytes and the ID index): 541 documents x 270 runs plus 48
  (146118), output equal to libexpat 2.10.0. Doc examples cover
  `Handler::input_context`, `Handler::id_attribute` and
  `Parser::input_context`.

## D-057 Unknown-encoding handler (module 13, slice 10) (2026-11-14)

- **Decision.** `Handler::unknown_encoding(name)` is
  `XML_UnknownEncodingHandler`: it receives the encoding name in UTF-8
  (the name given to `Options::encoding` or `Parser::set_encoding`, or
  the one an XML or text declaration names) and returns an
  `EncodingInfo` (`XML_Encoding`: `map`, `convert`, `release`) or `None`.
  It is called whatever `Handler::EVENTS` says, since the default
  refuses, as libexpat does without a handler. `convert` is a
  `Box<dyn Fn(&[u8]) -> i32 + Send + Sync>` that receives the bytes of one
  sequence; `release` is a `Box<dyn FnOnce() + Send + Sync>` that runs when
  the `EncodingInfo` is dropped unused, or, once the parser uses the
  encoding, when the parser is reset or dropped (an external entity
  parser: when it is freed), as libexpat calls `release`.
- **Core.** `handleUnknownEncoding` is ported in `parse::unknown`: the
  allocation of `XmlSizeOfUnknownEncoding()` bytes is charged to the
  tracker (`UNKNOWN_ENCODING`, 2016 bytes on 64-bit targets, compared with
  the C compiler by `tracker_sizes.rs`) and kept until reset or free even
  when the map is rejected; the map goes through `tok::Unknown::new`
  (module 6, D-017). The parser's encoding gains `Enc::Unknown`, with the
  encoding kept behind an `Arc` so that the scanning functions can borrow
  the parser mutably; the processors dispatch on it as on the built-in
  encodings. A declaration naming an unknown encoding continues with the
  next token in that encoding, and a failure leaves `m_eventPtr` at the
  name, as in `processXmlDecl`.
- **C interface.** `XML_SetUnknownEncodingHandler` and `XML_Encoding`.
  The handler and its data are copied to external entity parsers and kept
  by `XML_ParserReset`. A handler returning 0 has its `release` called at
  once.
- **Differences.** The converter may be called a different number of
  times: the port converts a name or a text in one pass where libexpat
  sometimes converts a character again after growing a buffer, and with
  a default handler set it converts the text of each event for
  `XML_DefaultCurrent`. A converter that is a function of its input, as
  `expat.h` describes it, sees no difference. `release` runs while the
  parser is being freed or reset and must not call functions on that
  parser.
- **Verification.** `scripts/capi-check.sh` adds handler set 21 (set 20
  with an unknown-encoding handler that implements the encodings of
  libexpat's own tests, so the upstream vectors that name them are
  parsed, and single-byte, multi-byte and rejected encodings with release
  functions) and edge cases: the name given at creation and at reset, the
  name in the XML declaration and in an external entity's text
  declaration or creation, refused and rejected maps, malformed
  sequences, byte-by-byte input, without and with namespaces. 541
  documents x 282 runs plus 48 (152610), output equal to libexpat 2.10.0.

## D-058 Allocation failure injection compared with libexpat (2026-11-15)

- **Decision.** The oracle gains `ParseOptions::fail_alloc_after`: the
  parser is created with `XML_ParserCreate_MM` and, once it exists, its
  memory suite grants `n` more calls (`malloc_fcn`, or `realloc_fcn` to a
  larger size) and returns `NULL` for every later one, as the allocators
  in libexpat's own tests do. The port has no allocator call at these
  points, so it fails at the same C allocation through the tracker that
  replays C's allocations (D-034): `AllocTracker::fail_allocations_after`
  counts one call per tracked `MALLOC` or growing `REALLOC` that the
  tracker allowed (C asks the memory suite only after
  `expat_heap_increase_tolerable`), plus the three plain `malloc_fcn`
  calls outside the tracker: the input buffer of `XML_GetBuffer` and the
  content models built for the element declaration handler (empty/any
  and `build_model`). A failed call is not recorded as a tracker event.
  Nothing changes when the injection is off.
- **Why.** Every allocation failure path of the parser (reported as
  `XML_ERROR_NO_MEMORY`, with the events before it) had only been
  reached through the tracker's amplification limit, at a few points per
  document. This compares every allocation point, including the ones
  inside external entity parsers, which share the root's memory suite.
- **Verification.** `tests/tests/oom_diff.rs` compares, for each document
  and option set, every failure point from the first allocator call
  after creation to the first one at which the parse no longer fails:
  the 541 upstream vectors under 4 option sets, 1,500 generated
  documents and 1,500 generated external entity cases under random
  options; 83,023 failure points, traces equal. Removing any one of the
  three untracked calls from the port makes the test fail.
- **Not covered.** A `realloc_fcn` call that shrinks a block is never
  failed (the port cannot tell it from a free in the tracker events;
  libexpat's callers treat its failure as out of memory). Through the C
  interface, `XML_ParserCreate_MM` still uses the suite only for content
  models and `XML_MemMalloc`/`XML_MemRealloc`/`XML_MemFree` (D-054), so a
  C caller's failing allocator does not make the port fail where
  libexpat would. A failure of the system allocator in the port aborts
  the process (README, "Limitations"); this decision does not change
  that.

## D-059 W3C XML Conformance Test Suite compared with libexpat (2026-11-15)

- **Decision.** `tests/tests/w3c_diff.rs` runs every test document of the
  W3C XML Conformance Test Suite (xmlts20130923, the 2,586 `TEST`
  entries of the sub-catalogues named in `xmlconf.xml`) through libexpat
  and the port and compares the traces, under five option sets: no
  external entities; every external entity read (parameter entity
  parsing always, the not-standalone handler returning true) fed whole,
  in 1-byte chunks, through the buffer API in 7-byte chunks, and with
  namespaces. The suite is not vendored: `scripts/w3c-check.sh`
  downloads it, checks its SHA-256 and runs the test (also a CI step);
  without `XMLCONF_DIR` the test prints a note and passes.
- **External entities.** They are read in memory through the oracle's
  `ExtHandler::Read`, keyed by system identifier as written. Before a
  test, every `SYSTEM` literal (and the system literal after `PUBLIC`) in
  the document and, transitively, in the files it names is resolved
  against the directory of the file containing it. The first resolution
  of a literal wins, so a literal that names different files from
  different directories (eduni errata-2e E18) gets one of them; both
  parsers see the same files.
- **Why.** The upstream vectors (541 documents) come from libexpat's own
  unit tests; the suite adds 2,586 documents written by other parties
  against the specification.
- **Result.** 12,930 runs, traces equal; 325 external entities read in
  the whole-input set. The assertion is equality with libexpat only. How
  libexpat classifies the documents (whole-input set): valid 480
  accepted, 332 rejected (306 in eduni errata-4e, the XML 1.0 fifth
  edition name characters; 25 XML 1.1; 1 eduni errata-2e); not-wf 1,414 rejected, 85
  accepted; invalid 227 accepted, 15 rejected; error 18 accepted, 15
  rejected. libexpat is a non-validating XML 1.0 (fourth edition names)
  parser, so these figures describe libexpat, not defects of the port.

## D-060 Drop-in shared library and libexpat's test suite against it (2026-11-15)

- **Decision.** `scripts/build-dropin.sh` builds `expat-capi` as
  `libexpat.so.1.10.0` with the soname `libexpat.so.1`, with libexpat's
  installed headers. `scripts/runtests-check.sh` builds libexpat 2.10.0's
  own test suite (`tests/runtests`, `XML_TESTING`, downloaded and checked
  against its SHA-256) against that shared library and runs it under all
  12 chunk size and reparse deferral settings (also a CI step). The 12
  tests that call libexpat internals instead of `expat.h` (the hash
  table, internal scanners and helpers, `expat_malloc` and friends) are
  listed in `crates/expat-capi/tests/runtests-white-box.txt` with the
  internal each calls; `crates/expat-capi/tests/c/runtests_whitebox.c`
  makes those internals fail the test that calls them. The check fails
  when any other test fails or a listed one passes.
- **What the suite found, and the changes.**
  - `XML_ParserFree` called from the `release` function of an unknown
    encoding freed the parser twice. The C interface now runs `release`
    first in `XML_ParserFree` and `XML_ParserReset`, as a handler (calls
    that would change the parser are refused; the position queries
    answer the current position), through the new
    `Parser::take_encoding_release`.
  - `XML_ExternalEntityParserCreate` returned `NULL` outside the external
    entity reference handler; libexpat allows it at any time. The new
    `Parser::external_parser` creates such a parser; the C interface keeps
    the parent busy until the child is freed (D-055 otherwise unchanged).
  - The amplification setters on an external entity parser returned
    success; libexpat returns `XML_PROP_ERROR_PARSER_NOT_ROOT` / `XML_FALSE`.
  - `XML_ParserCreate_MM` used the program's memory functions only for
    content models and `XML_Mem*` (D-054). The allocation tracker now
    drives an optional `MemorySuite` (public trait, `Parser::with_memory_suite`):
    one call wherever libexpat calls `malloc_fcn`, `realloc_fcn` or
    `free_fcn`, with libexpat's sizes: parser creation, every tracked
    allocation, external entity parsers, the input buffer, content models
    (the block the tracker allocated is the one handed to the element
    declaration handler) and the encoding name copied by
    `XML_ParserReset`. The C interface keeps the blocks by size and frees
    the rest with the parser. A failing call fails the parse where
    libexpat's fails, which D-058 compared at every allocation point.
  - `XML_ParserReset` keeps the parser's bindings on the free list with
    their URI buffers, as libexpat does (`moveToFreeBindingList`), so a
    later longer URI reallocates as in libexpat; they are counted by the
    new parser's tracker before the reset point.
  - Testing hooks behind the `testing` feature of `expat-capi`:
    `g_reparseDeferralEnabledDefault`, `g_bytesScanned` (from the new
    `Parser::bytes_scanned`) and `testingAccountingGetCountBytes*` (from
    `Parser::amplification_counts`).
- **Result.** 5,328 test runs (444 tests x 12 settings): 5,230 pass; the
  98 failing runs are the 12 white-box tests. Before these changes the
  suite aborted with a double free; with only the release fix, 1,130 runs
  failed.
- **Not covered.** After `XML_ParserReset`, the parser does not keep its
  tags, pools and other tables as libexpat does, so allocator calls after
  a reset can differ beyond bindings. The drop-in build is for Linux;
  other platforms' library names are not set up.

## D-061 Fallible allocation while parsing (2026-11-15)

- **Decision.** The parser's collections grow through
  `crates/expat/src/fallible.rs` (`TryGrow`, `try_copy`,
  `try_with_capacity`, `SortedMap`, `SeenNames`), which use
  `try_reserve` and report `NoMemory`. Pools, the hash tables, the tag
  stack, bindings, open entities, scaffolds, content models, attribute
  lists, the input buffer and entity text all go through it. A failure
  of the system allocator while parsing then ends the parse with
  `ErrorCode::NoMemory` (`XML_ERROR_NO_MEMORY` through the C interface)
  instead of aborting the process.
- **Check.** `crates/expat-capi/tests/system_oom.rs` installs a global
  allocator that fails the n-th allocation, for each n in turn, over a
  set of documents (namespaces, DTD with defaults and entities, content
  models, many attributes, external entities). The test is in
  `expat-capi` because the `expat` crate forbids `unsafe`. Current run:
  835 failure points, each ending with a normal return.
- **Not covered.** Creating, resetting and configuring a parser still
  abort on allocation failure (covered since D-065). The reference-count block of an internal
  entity's shared text (`Arc<Vec<u8>>`) is allocated infallibly, since
  stable Rust has no fallible `Arc` constructor; the test exempts it.
  A shrinking `realloc` was never failed by the test.

## D-062 Release procedure and comparison with libexpat's development branch (2026-11-15)

- **Decision.** `docs/RELEASING.md` writes down how the port follows a
  libexpat release (read the release, re-vendor, compare, port, record,
  release the crate), with D-042 as the worked example.
  `scripts/upstream-check.sh` compares the port with a libexpat branch
  (default `master`): it lists the library files that differ from the
  vendored copy, runs `scripts/capi-check.sh` with the branch as the C
  side and `scripts/runtests-check.sh` with the branch's test suite. The
  two scripts take `EXPAT_LIB` for this. `.github/workflows/upstream.yml`
  runs it every Monday and on demand, outside pull request CI.
- **First run** (master at `ab16d92`, 2026-11-13): six library files
  differ. The traces differ in `XML_GetInputContext` after an error
  (master returns the current input where 2.10.0 returns none), and the
  branch's test suite does not build against the port because it calls
  `XML_Parse64`, `XML_GetBuffer64` and `XML_ParseBuffer64`, new in the
  coming 2.11.0. Both are ported with the release that contains them,
  as the procedure says; until then the weekly job fails.

## D-063 Large benign DocBook and DITA documents against the default limits (2026-11-15)

- **Decision.** `scripts/doc-limits.sh` parses real documents with their
  DTDs and external entities through `expat.h` (`benches/docs/measure.c`),
  once with the vendored libexpat and once with expat-capi, and requires
  equal output. For each document it reports the outcome under the
  default limits and the smallest amplification factor and allocation
  tracker factor under which it parses, with the default activation
  thresholds and with the factors applied from the first byte.
- **Documents.** The PostgreSQL 17 manual (tag `REL_17_12`, DocBook XML
  4.5, one book of about 8 MB assembled from external entities; files the
  PostgreSQL build generates are left empty) and the DITA Open Toolkit
  4.3.4 user guide (352 DITA 1.3 and Lightweight DITA topics and maps,
  identifiers resolved through the toolkit's catalogs).
- **Results** (2026-11-15, the same for both): all 352 DITA documents
  parse with the defaults; the largest reads about 0.6 MB of DTD modules
  and stays below the 8 MiB activation threshold. The PostgreSQL manual
  is refused with the defaults (`XML_ERROR_AMPLIFICATION_LIMIT_BREACH`
  inside `ref/create_table.sgml`): its root file is 8,101 bytes, and
  libexpat counts the bytes of external entities as indirect, so once the
  activation threshold is passed the factor is about 1,687, above the
  default of 100. The allocation tracker does not stop it with the
  default threshold. An application parsing such a book raises the
  factor with `XML_SetBillionLaughsAttackProtectionMaximumAmplification`.
- **Not done.** The documents are not part of the throughput benchmarks;
  the script needs network access and is run by hand.

## D-064 Names by XML 1.0 Fifth Edition, as an option (2026-11-15)

- **Context.** libexpat classifies the characters of names by the Fourth
  Edition classes (Appendix B of XML 1.0), restricted to the Basic
  Multilingual Plane. The Fifth Edition (2008) replaced them with the
  broader productions [4] `NameStartChar` and [4a] `NameChar`, which
  accept every name the Fourth Edition accepts and also letters added to
  Unicode later and characters outside the BMP. In the W3C suite, 306
  Fifth Edition name tests are rejected by libexpat and by the port
  (D-059).
- **Decision.** The port keeps libexpat's rules by default and offers the
  Fifth Edition rules as an option, `Parser::set_fifth_edition_names`.
  The option is not part of libexpat and not part of the parity
  comparison: with it off, nothing changes, and every differential test
  runs with it off. It changes only which characters may appear in names
  (element and attribute names, entity and parameter-entity names,
  processing-instruction targets, name tokens, namespace prefixes);
  characters outside names and every other well-formedness rule stay as
  in libexpat.
- **How.** `tok::Fifth` wraps a built-in encoding and replaces only its
  name predicates; byte types, validity checks and conversion are the
  wrapped encoding's. Characters below U+0100 are classified alike by
  both editions, so the byte-type tables are shared. For an encoding
  from `Handler::unknown_encoding`, `Unknown::with_fifth_edition_names`
  classifies the mapped single bytes again. The parser selects the
  wrapped encoding where it selects an encoding (`decided_enc`, the
  initial scan, internal entity text), so the default path is the code
  it was before.
- **Setting.** Refused while a parse is under way; external entity
  parsers take their parent's setting; `Parser::reset` turns it off, as
  `XML_ParserReset` restores `XML_SetReparseDeferralEnabled`. Not in the
  C interface: a function there would be a symbol libexpat does not
  have.
- **Checks.** `naming/tests.rs` checks over the whole BMP that every
  Fourth Edition name character is a Fifth Edition one.
  `tests/fifth_names.rs` covers each kind of name in UTF-8, UTF-16LE and
  UTF-16BE, characters that stay errors, malformed UTF-8, Latin-1, names
  split across buffers, and the setting's rules. `w3c_diff.rs`
  (`w3c_suite_with_fifth_edition_names`) runs the suite with the option
  against libexpat and asserts that the option only turns rejections
  into acceptances (or a later error) and accepts no document that is
  not well-formed for the Fifth Edition.
- **Result** (2026-11-15): with the option, 644 documents that libexpat
  rejects are accepted: the 306 valid and 12 invalid Fifth Edition
  tests, 304 tests marked not well-formed for editions 1 to 4 only, and
  22 XML 1.1 tests whose names follow the same rules (19 valid, 3
  invalid); 16 not-well-formed documents are still rejected, with an
  error at a later token. No document is accepted that is not
  well-formed for the Fifth Edition.

## D-065 Fallible allocation when creating, configuring and resetting a parser (2026-11-16)

- **Decision.** `parse::Parser::try_new` makes the parser's initial
  memory (the encoding name, the attribute array) with the fallible
  functions of D-061; `Parser::new` keeps its signature and calls it.
  The public API adds `Parser::try_with_options` and
  `Options::try_encoding`, which return `None` on a failure of the
  system allocator; `Parser::with_memory_suite` uses them.
  `set_encoding`, `reset` and the creation of an external entity parser
  copy fallibly and report failure as before (`false`, `None`).
- **C interface.** The handle is allocated with `std::alloc::alloc` and
  checked for `NULL` (`into_handle`), with the layout `Box` uses, so
  `XML_ParserFree` is unchanged. `XML_ParserCreate`,
  `XML_ParserCreateNS`, `XML_ParserCreate_MM` and
  `XML_ExternalEntityParserCreate` return `NULL`; `XML_SetEncoding` and
  `XML_SetBase` return `XML_STATUS_ERROR`, with `XML_SetBase` copying
  first so that the old base stays; `XML_ParserReset` returns
  `XML_FALSE`. These are the results libexpat gives when its `malloc`
  fails in the same calls.
- **Check.** `system_oom.rs` (`every_allocation_failure_in_creation_and_reset_returns`)
  arms the failing allocator before `XML_ParserCreateNS` and runs
  creation, `XML_SetEncoding`, `XML_SetBase`, a parse,
  `XML_ParserReset`, `XML_ExternalEntityParserCreate`, a parse of the
  child and `XML_ParserFree`, failing each allocation in turn in a
  child process: 103 failure points, each returns. Without the C
  interface changes all 103 abort.
- **Not covered.** The reference-count blocks of the shared control and
  the input buffer (`Arc`) are still allocated infallibly, like the
  shared entity text of D-061; the test exempts their layouts
  (`internal::parse::control_block_layout` under `internal-api`, a
  dev-dependency feature of `expat-capi`). `XML_ParserCreate_MM` with a
  suite also allocates the suite's `Arc` infallibly. D-067 reserves
  before each of these.

## D-066 Throughput on x86_64 Linux in a manual workflow (2026-11-16)

- **Context:** the throughput figures (REPORT.md "Benchmarks") came from one
  aarch64 VM; no x86_64 machine was available outside CI.
- **Decision:** `.github/workflows/bench.yml` runs `benches/filc/` on a
  GitHub-hosted x86_64 Linux runner, on demand and on pushes to `bench/**`
  branches, never on pull requests. It downloads the Fil-C release named in
  the workflow, builds the port (release and LTO), C libexpat 2.10.0 with
  clang and gcc and with Fil-C, and publishes the table in the job summary
  and as an artifact. `run.sh build` now skips Fil-C when `FILC` is unset.
- **Result:** one run (43908573224, code of D-065): the port 1.61x-3.29x of
  Fil-C (median 2.88x) and 0.54x-0.99x of C clang `-O2` (median 0.80x),
  event counts equal in all 20 cells.
- **Consequences:** hosted runners are shared machines, so the figures are
  indicative and are reported as one run; they are not a CI gate.

## D-067 Reservations before `Arc` and `Box`, and a fallible memory suite (2026-11-16)

- **Context.** After D-065 the remaining allocations that abort on a
  failure of the system allocator were the reference-count blocks of
  `Arc` (shared control, input buffer, internal entity text, unknown
  encoding, application memory suite) and the boxed closures of an
  unknown encoding. Stable Rust has no fallible `Arc` or `Box`
  constructor (`Arc::try_new` is unstable), and the `expat` crate
  forbids `unsafe`. Extending the test to `XML_ParserCreate_MM` and an
  unknown encoding also showed allocations of the C interface that
  aborted: the tables of the memory suite (`CSuite`), the encoding name
  passed to the handler, and the size list of `attach_suite`.
- **Decision.** `fallible::try_arc` and `probe_arc` reserve a block of
  the `Arc` block's size (two counts and the value, `repr(C)` layout)
  with `try_reserve_exact`, free it, and return `NoMemory` when the
  reservation fails; `Arc::new` follows. The C interface does the same
  for its `Arc` and for the closures of an unknown encoding (`try_box`).
  `CSuite` reserves room in its tables before calling `malloc_fcn` or
  `realloc_fcn` and keeps a size's entry once made, so that putting a
  block back never allocates. The encoding name for the handler is
  copied on the stack below 128 bytes and fallibly above. A failure is
  reported as the call's own failure: `NULL`, `XML_ERROR_NO_MEMORY`, or
  for the unknown-encoding closures `XML_ERROR_UNKNOWN_ENCODING`, with
  the release function called.
- **Check.** `system_oom.rs` creation test now also runs
  `XML_ParserCreate_MM` with a suite and parses a document in an
  unknown encoding with a converter and a release function: 155 failure
  points, each returns. Before the C interface changes 17 of them
  aborted. The test exempts an allocation that directly follows the
  release of a reservation of the same size, and the two layouts of
  D-065, so that it refuses the reservations and not `Arc::new`.
  Only the thread that runs the parser is counted and refused; the test
  harness's other threads allocate at times that vary between runs.
  On macOS `std::sync::Mutex` allocates its system mutex on first lock,
  infallibly; `CSuite` guards its tables with a spin lock that needs no
  allocation (a parser is used from one thread at a time).
- **Limits.** A reservation is not the allocation: memory taken by
  another thread between the two still makes `Arc::new` or `Box::new`
  abort. With one thread, the allocator is asked for a block of the size
  just freed.

## D-068 Prebuilt drop-in library on GitHub releases (2026-11-16)

- **Context.** The published crate is the Rust API; the C interface
  (`crates/expat-capi`, D-047 to D-060) was only available by building
  the repository, and the README still described it as a first part.
- **Decision.** A manual workflow (`dropin.yml`, input: a release tag)
  checks out the tag, runs `scripts/runtests-check.sh`, builds
  `scripts/build-dropin.sh` on `ubuntu-22.04` (x86_64) and
  `ubuntu-22.04-arm` (aarch64), and uploads
  `expat-capi-dropin-<tag>-linux-<arch>.tar.gz` (lib, include, licences,
  a README) with its SHA-256 to that tag's release. The older Ubuntu
  image keeps the glibc requirement low. The C interface stays off
  crates.io.
- **Consequences.** Users can try the port under existing C programs
  without a Rust toolchain. Only Linux is built; macOS and Windows
  shared libraries are not provided. Tests that call libexpat internals
  remain unsupported (D-060).


## D-069 Re-target the port and the oracle to libexpat 2.11.0 (2026-12-13)

- **Decision.** The frozen target moves from 2.10.0 to **libexpat 2.11.0**
  (tag `R_2_11_0`, commit `bbdb35e85b68284cb20ad8876c56e9b80175babb`),
  following `docs/RELEASING.md` with D-042 as the example: the oracle is
  re-vendored byte for byte in a commit of its own and built with
  `-fno-strict-aliasing` as libexpat's own builds are (#1495), and the
  port follows every change observable through the differential harness.
- **Security fixes.**
  - CVE-2026-124317 (#1492): `unknown_toUtf8` and `unknown_toUtf16` stop
    with `XML_CONVERT_INPUT_INCOMPLETE` before a multi-byte sequence that
    extends past the input. This is divergence Q-5 of the port (D-035):
    the port never read past the buffer but stopped elsewhere than C. C
    and the port now agree, and the tests that pinned the port compare
    both.
  - CVE-2026-134703 (#1519): the UTF-16 to UTF-16 converter first cuts the
    input to what fits in the output (reporting
    `XML_CONVERT_OUTPUT_EXHAUSTED` when it had to cut, even a single odd
    byte), then leaves a high surrogate among the last two bytes for the
    next call. Only `XML_UNICODE` builds pass UTF-16 to handlers; the port
    and its C interface report UTF-8 only, so no handler could receive an
    isolated surrogate. The converter, used by the tokenizer tests, is
    ported and compared with C on every string up to three units.
  - CVE-2026-128241 (#1502) is in `xmlwf`, which the port does not have.
  - `tests/tests/cve_2_11_0.rs` runs the upstream reproducers.
- **What else the port follows.**
  - Names (#1507): `nametab.h` follows XML 1.0 Fifth Edition, U+00AA,
    U+00B5 and U+00BA are no longer name characters in `latin1tab.h`, and
    `utf8_isNmstrt4` and the UTF-16 surrogate pair tests accept
    U+10000..U+EFFFF. The tables are regenerated (`gen_tables.py`), the
    4-byte predicates compared with C on every lead and second byte and
    on every surrogate pair. The Fifth Edition option of D-064 now
    classifies exactly as the default (checked on every BMP code unit);
    `Parser::set_fifth_edition_names` is deprecated and changes nothing.
  - `size_t` instead of `int` (#1462, #1464, #1465, #1466, #1475, #1479,
    #1480, #1487): `BLOCK.size`
    (two-word block header; `poolBytesToAllocateFor` and `poolGrow` in
    `size_t`, blocks no longer limited to `INT_MAX` characters),
    `TAG.rawNameLength`, `CONTENT_SCAFFOLD`, the DTD scaffold counters,
    `dtd->scaffIndex` elements and `m_lastBufferRequestSize`. The tracker
    charges the new sizes; `tracker_sizes.rs` compares them with the C
    compiler. Dropped `INT_MAX` checks (`m_attsSize`, entity value
    lengths, `getAttributeId`, `nextScaffoldPart`) are dropped in the port
    too; the entity declaration handler call refuses a value longer than
    `INT_MAX` (NO_MEMORY), and `build_model` refuses a model with more
    children than an `unsigned int` holds.
  - Input buffer (#1430, #1455, #1476, #1481, #1491, #1501, #1503,
    #1505, #1506):
    `XML_Parse64`, `XML_GetBuffer64` and `XML_ParseBuffer64` (in the C
    interface; the Rust API takes `usize` lengths already). The first
    `XML_Parse` call of a document parses its input in place and copies
    only what the next call needs; the port parses a copy of the input in
    a temporary buffer with the same offsets. The buffer starts at
    `INIT_BUFFER_SIZE` (it doubled once before comparing in 2.10.0) and
    may exceed `INT_MAX` bytes. After an error in such a call the event
    pointer is rescued into the parser's buffer and the byte index
    rewound; calls that leave the parser waiting for input move the event
    pointer to the parse position (`advanceEventPtr`).
  - Handlers (#1469, #1485): character data and default text go to the C
    handlers in pieces of at most `INT_MAX` bytes, and a handler that
    clears itself gets no further piece.
  - `XML_GetInputContext` and `XML_GetInputContext64` answer only from
    inside a handler (#1471); `Parser::input_context` of the Rust API
    still answers between calls, from the parser's own buffer.
  - `m_idAttIndex` is initialised to -1 in `parserInit` (#1517), which is
    what the C interface returned already: the difference of D-056 is
    gone.
- **Found on the way.** `XML_ParserReset` kept the parser's input buffer
  in libexpat (`parserInit` empties it) but not in the port, so a pointer
  from `XML_GetBuffer` before the reset dangled; libexpat 2.11.0's
  `test_parsebuffer64` writes through one. The port now keeps the buffer.
- **Not ported (no observable effect in the port).** The `xmlwf` changes;
  build system, documentation and CI changes; `XmlGetUtf16*Encoding*`
  accessors for the test suite (white-box, D-060); type-only changes
  (`NULL` for `0`, #1477; debug level literals, #1468); `lookupWithLength`
  scope changes; `XML_CONTEXT_BYTES == 0` branches.
- **Consequences.** The port, the README, the crate docs, STATE and the C
  interface version say 2.11.0. Divergences Q-5 and the `m_idAttIndex`
  note of D-056 are closed; Q-2 no longer depends on chunking in C, and
  Q-1 still does. `upstream.traces.jsonl` is regenerated (one vector: a
  name outside the BMP is now accepted). Tests that pinned 2.10.0
  behaviour now pin 2.11.0's: positions after repeated errors, the
  trailing CR of Q-2, the first buffer size, the input context between
  calls, an external parameter entity's position after a successful
  final call, tracker line numbers of the 2.11.0 `xmlparse.c`. Buffer
  requests near `INT_MAX` now allocate, so the generated requests stay at
  a few megabytes. `scripts/runtests-check.sh` builds libexpat 2.11.0's
  test suite (new files `fifth_edition_tests.c`, `utfx.c`), fails when
  `runtests` does not finish, and its white-box stand-ins free the
  test's parser before failing, because 2.11.0's allocation tests check
  for leaks in their teardown, which minicheck skips after a failure:
  5457 of 5556 runs pass, the 99 others are the 13 white-box tests. The
  drop-in file is `libexpat.so.1.14.0`, the name libexpat 2.11.0
  installs. The size of the parser structure with a four-byte
  `unsigned long` (1088) is computed and still to be confirmed on the
  Windows CI job.

## D-070 Several external entity parsers created outside a handler (2026-12-13)

- **Problem.** libexpat lets `XML_ExternalEntityParserCreate` be called
  outside the external entity reference handler any number of times. In
  the C interface such a parser borrowed its parent's Rust parser from
  creation (D-060), so a second call returned `NULL`. CPython's
  `test_pyexpat.ParentParserLifetimeTest.test_parent_parser_outlives_its_subparsers__multiple`
  creates two this way. The approach follows a pull request on a fork of
  this repository, which was not merged.
- **Decision.** Such a parser takes its parent's state at its first use,
  not at creation:
  - Creation still makes the Rust child once, to check that it can be
    made and to copy its settings (base, reparse deferral, stopper), then
    drops it and keeps the context and encoding (`Core::Pending`). The
    parent lists its pending parsers.
  - The first call that reaches the Rust parser (a parsing call, a
    setting, a position query) makes the child again from the parent's
    current state and keeps the parent busy until `XML_ParserFree`, as
    D-060 did from creation.
  - Freeing the parent first closes the parsers not used yet: their
    parsing calls fail with `XML_ERROR_FINISHED`, as for a parser closed
    when its handler returns.
  - `Core::Closed` no longer holds a placeholder `Parser`, whose creation
    could not fail gracefully under allocation failure (D-065).
- **Remaining differences from libexpat.** A pending parser sees what the
  parent declared between its creation and its first use, where libexpat
  copies at creation. While one such parser holds the parent, the parent
  and its other such parsers refuse parsing calls. Inside the handler,
  one external entity parser can be open at a time, as before.
- **Tests.** `several_external_entity_parsers_outside_a_handler` and
  `freeing_the_parent_closes_its_unused_external_entity_parsers` in
  `crates/expat-capi/src/tests.rs`; the existing external entity test no
  longer expects a second parser to be refused.

## D-071 ClusterFuzzLite in CI (2026-12-15)

- **Problem.** The fuzz targets ran only as a 60-second smoke per target
  (`fuzz-smoke` job) and in manual runs. A request to add the project to
  OSS-Fuzz is open and may take long or be declined.
- **Decision.** Run ClusterFuzzLite on GitHub Actions:
  - `.clusterfuzzlite/` (Dockerfile, build.sh, project.yaml) builds the
    six cargo-fuzz targets with AddressSanitizer in
    `gcr.io/oss-fuzz-base/base-builder-rust`, with the committed corpora
    as seed corpora and the limits of `scripts/fuzz-smoke.sh`
    (`max_len` 65536, `rss_limit_mb` 2048). The image's pinned nightly
    (rustc 1.91) is older than the crates' `rust-version`, so the
    Dockerfile installs the current nightly and build.sh selects it.
  - `cflite_pr.yml`: pull requests touching code, 10 minutes in total.
  - `cflite_batch.yml`: daily at 03:00 UTC, one hour in total.
  - No storage repository: corpora are not kept between runs; each run
    starts from the committed ones.
- **Remaining.** No UndefinedBehaviorSanitizer or coverage reports; the
  build does not use the OSS-Fuzz helper locally (no Docker), so the first
  workflow run is the build test.

## D-072 libexpat's xmlwf and run-xmltest against the drop-in library (2026-12-15)

- **Problem.** The drop-in library was checked with libexpat's
  `tests/runtests` (D-060) and the port with the W3C suite through the
  Rust harness (D-059), but not with libexpat's own `xmlwf` program and
  its `run-xmltest` target, which is how libexpat itself runs the W3C
  suite.
- **Decision.** `scripts/xmltest-check.sh` downloads the libexpat 2.11.0
  release and `xmlts20130923.zip` (the archive libexpat's build uses),
  checks both SHA-256 sums, builds `xmlwf` from the release sources
  (`xmlwf.c`, `xmlfile.c`, `codepage.c`, `unixfilemap.c` and the `xcs.c`
  string helpers) with the drop-in `expat.h`, links it only against the
  drop-in `libexpat.so.1` (checked with `ldd`), runs the release's
  `tests/xmltest.sh` and `fix-xmltest-log.sh`, and compares the log with
  `tests/xmltest.log.expected` as `make run-xmltest` does. The script
  runs in the `check` CI job after `runtests-check.sh`.
- **Result.** The log is identical to libexpat's expected log: 1493
  passed, and the same 8 failures libexpat expects (one canonical output
  difference, one missing DTD file and six documents not reported as not
  well-formed). This also exercises `xmlwf`'s canonical output (`-d`) and
  its file-mapping input path against the drop-in library.
- **Remaining.** Linux only, as the drop-in build.

## D-073 libexpat's debug environment variables are not read (2026-12-15)

- **Superseded in part by D-074**: `EXPAT_ACCOUNTING_DEBUG` and
  `EXPAT_ENTITY_DEBUG` are read by the C interface since D-074;
  `EXPAT_MALLOC_DEBUG` and `EXPAT_ENTROPY_DEBUG` stay unread.

- **Problem.** libexpat reads four environment variables at parser
  creation (`getDebugLevel`, `xmlparse.c`) and then prints diagnostics to
  standard error: `EXPAT_ACCOUNTING_DEBUG` (amplification counters and the
  bytes each step adds), `EXPAT_ENTITY_DEBUG` (entity open and close with
  depth and sizes), `EXPAT_MALLOC_DEBUG` (allocation tracker) and
  `EXPAT_ENTROPY_DEBUG` (the hash salt). The port did not mention them.
- **Decision.** Do not read them, in the crate or in the C interface, and
  document it as a difference (README, "Differences from libexpat"; crate
  docs):
  - The crate is `no_std` and does no I/O; reading the environment and
    writing to standard error would add both to every program that uses
    it.
  - The output is diagnostic only: in libexpat the result, error code
    and position do not depend on it. Its lines name `xmlparse.c` source
    lines and pointer values, which the port cannot give in a form that
    matches libexpat.
  - The C interface could print an equivalent from the counters the port
    already has (`Parser::amplification_counts`); this is left until a
    user needs it.
- **Also.** The README section "Limitations" becomes "Differences from
  libexpat", written for a reader of the C interface: it lists only what
  differs, moves what libexpat shares (no I/O, unfixed upstream issues,
  amplification limits) out of the list, and puts the Rust API notes in a
  subsection of their own. The crate docs no longer say that a failure of
  the system allocator aborts the process while parsing (out of date since
  D-061).

## D-074 EXPAT_ACCOUNTING_DEBUG and EXPAT_ENTITY_DEBUG output (2026-12-15)

- **Problem.** D-073 left libexpat's debug output out. Its main use is
  diagnosing a document refused by the amplification limit without having
  the document: the user sets the two variables and sends the output,
  which shows each counted token and each entity opened, closed and sized.
  A user of the drop-in library could not do that.
- **Decision.** Produce the same lines:
  - The crate keeps doing no I/O and does not read the environment.
    `Parser::set_debug_output(Some(DebugOutput::new(accounting_level,
    entity_level, id, sink)))` sends each line to a function; external
    entity parsers created afterwards report through it (one level further
    from the root parser, as in libexpat).
  - The C interface reads `EXPAT_ACCOUNTING_DEBUG` and
    `EXPAT_ENTITY_DEBUG` as libexpat's `getDebugLevel` does (`strtoul`,
    base 10, 0 for anything else) when a parser is created
    (`XML_ParserCreate`, `XML_ParserCreateNS`, `XML_ParserCreate_MM`) or
    reset, and writes the lines to standard error. The parser handle
    stands where libexpat prints the root parser's address.
  - The lines have libexpat's format (`accountingReportStats`,
    `accountingReportDiff`, `entityTrackingReportStats`), levels and
    escaping (`unsignedCharToPrintable`). The source location names the
    port's file and line (`parse/content.rs:362`, taken with
    `#[track_caller]`) instead of `xmlparse.c`.
  - The entity statistics (`m_entity_stats`: entities ever opened, depth,
    maximum depth) are only kept while the entity level is not 0; nothing
    else reads them. The size computation of D-069 reports `START` and
    `STOP` and counts its depth as libexpat's does.
  - `externalEntityContentProcessor` is a processor of its own again
    (`Processor::ExternalEntityContent`, `XML_ACCOUNT_ENTITY_EXPANSION`);
    as in libexpat, an external entity parser returns to
    `contentProcessor` (`XML_ACCOUNT_DIRECT`) after an internal entity or
    a CDATA section. The counts did not depend on it (an external entity
    parser's bytes are never direct); the `DIR`/`EXP` label does.
- **Check.** `scripts/debug-output-check.sh` (CI, after
  `xmltest-check.sh`) builds a second `xmlwf` with libexpat 2.11.0 itself
  and parses each document of the W3C suite with both programs at the
  highest levels, once as is and once with external entities (`-p`):
  6156 runs, identical standard error apart from the parser address and
  the source location. `crates/expat/tests/debug_output.rs` checks the
  Rust API against libexpat's lines for one document.
- **Remaining.** `EXPAT_MALLOC_DEBUG` and `EXPAT_ENTROPY_DEBUG` are not
  read (the hash salt comes from the program or the C interface's own
  source; the allocation tracker output is not ported). Where divergence
  Q-4 applies (D-029), the accounting lines after that token differ as
  the counters do. With output on, each line is built in memory from the
  Rust allocator.
- **Reading the variables (2026-12-16)**: the C interface reads them
  with `getenv` (on Windows `GetEnvironmentVariableA`) into a 64-byte
  buffer on the stack, not with `std::env::var_os`, which allocates on
  Windows: a parser created while the system allocator fails must still
  return normally (D-065), and the system allocation failure tests hung
  on Windows until the job's six-hour limit. A value longer than 63
  bytes counts as unset. The test and coverage jobs now stop after two
  hours.

## D-075 Element declarations across parameter entity parsers (2026-12-19)

- **Problem.** CVE-2026-154165 (libexpat through 2.11.0, fixed in master
  by PR #1575, merge d2fde09e, not yet released): a parameter entity
  parser shares the document's DTD, including `in_eldecl`, `scaffLevel`
  and `scaffCount` of an element declaration in progress. An entity whose
  parser starts another declaration inside it, or leaves one unfinished,
  makes `XML_ROLE_GROUP_CLOSE` in the document's parser index
  `scaffIndex[-1]` (out-of-bounds write, reproduced with AddressSanitizer
  on the vendored 2.11.0 with libexpat's test
  `test_misc_shared_dtd_robustness_linear`). The port shares the same
  state (D-032) but used `saturating_sub` and checked indexing, so it did
  not write out of bounds; it called the element declaration handler with
  a model without nodes, and `expat-capi` passed the program a
  zero-sized block as `XML_Content` (an out-of-bounds read for any
  program that looks at the root node).
- **Decision.** Port the fix ahead of the next libexpat release:
  - Around each external entity reference handler call with a `NULL`
    context (`external_param_entity`), save `in_eldecl` and `scaff_level`;
    when the call leaves either changed, restore both and fail the
    reference (`XML_ERROR_EXTERNAL_ENTITY_HANDLING`), as
    `callExternalEntityRefHandler` does.
  - `XML_ROLE_ELEMENT_NAME` with a declaration in progress is a syntax
    error. `XML_ROLE_GROUP_CHOICE` (first connector),
    `XML_ROLE_CONTENT_PCDATA` and `XML_ROLE_GROUP_CLOSE*` with no open
    group are syntax errors. No model is built from zero nodes.
  - `XML_ERROR_NOT_SAFE_TO_START` (45) and its text are added. libexpat
    master returns it when an external entity parser starts while another
    parser sharing the DTD is busy (`isAnyParserSharingTheDtdBusy`). In
    `expat-capi` a pending external entity parser (D-070) that cannot take
    its parent's state returns it; before, the call failed with the error
    code unset.
- **Not ported (yet).** Master also sets `in_eldecl` and resets the
  scaffold on `XML_ROLE_ELEMENT_NAME` without an element declaration
  handler (commit 898e041c). That changes allocation counts compared with
  the 2.11.0 oracle for every document with element declarations, and is
  not needed for memory safety here: without a handler the entity's parser
  never resets the shared scaffold, so it cannot unbalance it. It comes
  with the next libexpat release port. libexpat's 2.11.0 header (installed
  with the drop-in library) does not name code 45.
- **Check.** `crates/expat/tests/shared_dtd.rs` (public API: the linear
  case, a complete nested declaration, declarations from an entity between
  declarations still accepted) and
  `nested_element_declaration_across_parsers_fails` plus the
  `XML_ERROR_NOT_SAFE_TO_START` assertion in `expat-capi`. A C program
  with libexpat's three new tests gives the same status and error codes
  with the drop-in library as with libexpat master (`linear` and
  `nested_element_false_positive`: 21; `tree`: 45 on the second
  subparser), while the vendored 2.11.0 aborts under AddressSanitizer.

## D-076 Attribute defaulting over valued declarations only (2026-12-19)

- **Problem.** CVE-2026-141595 (libexpat through 2.11.0, fixed in master
  by PR #1535, merge d6febd89): `storeAtts` loops over all of an element's
  attribute declarations for every start tag, also those without a
  default value (`#IMPLIED`, `#REQUIRED`). A DTD with many such
  declarations and a document with many start tags take time proportional
  to their product. The port had the same loop (5000 `#IMPLIED`
  declarations, 20000 start tags: 63 ms in a release build).
- **Decision.** `ElementType::value_default_index` lists the indices of
  the declarations with a value, in declaration order, as master's
  `valueDefaultIndex`; `define_attribute` appends to it and the DTD copy
  of an external entity parser rebuilds it. The defaulting loop reads only
  those entries (4 ms for the same document). Its Rust memory is reserved
  before the tracker's record, as elsewhere (D-061).
- **Not ported (yet).** Master allocates the index through the parser's
  allocator, which adds allocations to its counts. The port's allocation
  tracker keeps 2.11.0's counts until the next libexpat release port.
- **Check.** `crates/expat/tests/default_attributes.rs` (defaults applied,
  their order and the specified count, also in an external entity parser)
  and the oracle comparisons of the workspace tests, unchanged.

## D-077 Suspension inside a CDATA section of an internal entity (2026-12-19)

- **Problem.** CVE-2026-141596 (libexpat through 2.11.0, fixed in master
  by PR #1545, merge c878885f): when a handler suspends the parser inside
  a CDATA section that comes from an internal entity, `doContent` sets
  `cdataSectionProcessor`, which resumes in the document's buffer rather
  than in the entity's text; libexpat 2.11.0 can dereference `NULL`
  there. The port mirrored the processor change: no crash, but the same
  wrong result (libexpat's test document gives `abZ</doc>` and
  `XML_ERROR_UNCLOSED_CDATA_SECTION`).
- **Decision.** As in master: `Entity::inside_cdata` is set when the
  section is suspended inside an open internal entity, the processor
  stays `InternalEntity`, and `internal_entity_processor` resumes with
  `do_cdata_section` until the section ends, then clears the flag and
  re-enters. The entity counts as incomplete while the flag is set.
- **Check.** `crates/expat/tests/cdata_entity_suspend.rs` (master's two
  tests and a case with nested entities and a document CDATA section). A
  C program with the same documents gives identical status, error code
  and character data with the drop-in library and with libexpat master.
  `scripts/capi-check.sh` compares the drop-in library with libexpat
  2.11.0 on the test vectors with suspension at every event, so its C side
  now gets master's fix from `scripts/patches/cve-2026-141596.patch`,
  applied to a copy of the vendored sources (the vendored tree stays as
  released). Without it, the vectors with CDATA sections in internal
  entities differ in exactly this way.

