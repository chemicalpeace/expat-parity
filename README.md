# Expat-Parity

A memory-safe Rust port of [libexpat](https://github.com/libexpat/libexpat)
2.11.0, the stream-oriented XML parser, verified by differential testing and
fuzzing against the vendored C reference. The crate is published as `expat`.

> **Status: `0.1.0-beta.4`, experimental.** This is an early-use MVP: the
> parser core (tokenizer, prolog, content, namespaces, DTD, internal
> entities, allocation limits) is ported and compared with libexpat, but the public
> API covers only part of libexpat's (see [Differences from libexpat](#differences-from-libexpat)), may
> change before 0.1.0, and has not been used in production. See
> [`docs/STATE.md`](https://github.com/chemicalpeace/expat-parity/blob/main/docs/STATE.md)
> for exactly what is done.

## Why

libexpat is embedded almost everywhere XML is parsed (CPython, browsers, OS
platforms) and has a long CVE record of memory-safety bugs. The aim is a port
whose behaviour is the same as libexpat's — same events, same errors, same
error positions — without memory-unsafety: `crates/expat` is
`#![forbid(unsafe_code)]`. How "the same" is defined and checked is described
in [`docs/ARCHITECTURE.md`](https://github.com/chemicalpeace/expat-parity/blob/main/docs/ARCHITECTURE.md).

## Usage

```toml
[dependencies]
expat = "=0.1.0-beta.4"
```

The parser is fed the document in one or more pieces; the last piece is
marked final. Events go to a `Handler`, whose `EVENTS` constant says which
events are reported:

```rust
use expat::{Events, Handler, Options, Parser};

#[derive(Default)]
struct Collect {
    elements: Vec<Vec<u8>>,
    text: Vec<u8>,
}

impl Handler for Collect {
    // Report only these two events (the default is `Events::ALL`).
    const EVENTS: Events = Events::NONE.start_element(true).character_data(true);

    fn start_element(&mut self, name: &[u8], _attributes: &[(&[u8], &[u8])], _specified: usize) {
        self.elements.push(name.to_vec());
    }

    fn character_data(&mut self, data: &[u8]) {
        self.text.extend_from_slice(data);
    }
}

fn main() -> Result<(), expat::Error> {
    // The salt keys the parser's hash tables. Use 16 bytes that whoever supplies
    // the document cannot predict (see "Hash salt" below); the fixed bytes here
    // are only for the example.
    let salt = [0x5a; 16];

    let mut parser = Parser::with_options(salt, Options::new().namespace_separator(b'|'));
    let mut collect = Collect::default();
    parser.parse_with(&mut collect, b"<doc xmlns='urn:x'><item>one</item>", false)?;
    parser.parse_with(&mut collect, b"<item>two</item></doc>", true)?;

    assert_eq!(collect.elements, [&b"urn:x|doc"[..], b"urn:x|item", b"urn:x|item"]);
    assert_eq!(collect.text, b"onetwo");

    // Errors carry libexpat's error code and the position where it occurred.
    let mut parser = Parser::new(salt);
    let error = parser.parse(b"<a></b>", true).unwrap_err();
    assert_eq!(error.code(), expat::ErrorCode::TagMismatch);
    assert_eq!(error.to_string(), "mismatched tag at line 1, column 5");
    Ok(())
}
```

`Parser::new(salt)` detects the encoding from the input and does no
namespace processing; `Options` sets an encoding name and a namespace
separator. `Parser::parse` parses without callbacks. Strings are passed as
UTF-8 `&[u8]`, whatever the document's encoding. The API documentation is on
[docs.rs](https://docs.rs/expat).

### Hash salt

libexpat seeds its hash tables from an entropy source. This crate is
`no_std` and has none, so the caller passes the 16-byte salt. If an attacker
who supplies the document can predict the salt (a constant, as in the
examples, or a guessable value), they can craft names that collide in the
parser's hash tables and make parsing much slower (hash flooding). Use bytes
from a cryptographic random source, for example the `getrandom` crate, for
documents you do not trust.

## C interface (drop-in libexpat)

The `expat` crate on crates.io is the Rust API only. The repository also
has `crates/expat-capi`, libexpat's C interface (`expat.h`) over the
port, which builds as a drop-in replacement for libexpat 2.11.0 on Linux:
`scripts/build-dropin.sh` produces `libexpat.so.1` and the headers, and a
program built against libexpat runs against it with `LD_LIBRARY_PATH`.
libexpat 2.11.0's own test suite (`tests/runtests`) passes against it
except 13 tests that call libexpat internals rather than `expat.h`
(`scripts/runtests-check.sh`, D-060). libexpat's `xmlwf` program, built
from the 2.11.0 sources and linked against it, gives the same
`run-xmltest` log as libexpat (`tests/xmltest.log.expected`: 1493 passed,
8 expected failures; `scripts/xmltest-check.sh`, D-072). From 0.1.0-beta.2, prebuilt
archives for Linux x86_64 and aarch64 are attached to the GitHub
releases (D-068). The C interface is not published as a crate.

## Differences from libexpat

The port aims to behave as libexpat 2.11.0 does. What differs, as seen by
a program that uses the C interface (`expat.h`, the drop-in library):

- **Platforms.** The drop-in library is built for Linux only; library
  names and symbol versioning for macOS and Windows are not set up.
- **Internal functions.** Functions that are not declared in `expat.h`
  are not provided. The 13 tests of libexpat's `tests/runtests` that call
  them fail (`crates/expat-capi/tests/runtests-white-box.txt`).
- **Debug environment variables.** `EXPAT_ACCOUNTING_DEBUG` and
  `EXPAT_ENTITY_DEBUG` print the same lines to standard error as in
  libexpat, except that the source location names the port's file and
  line (`parse/content.rs:362`) instead of `xmlparse.c` (D-074).
  `EXPAT_MALLOC_DEBUG` and `EXPAT_ENTROPY_DEBUG` are not read (D-073).
- **Memory functions.** With `XML_ParserCreate_MM`, the program's
  `malloc_fcn`, `realloc_fcn` and `free_fcn` are called where libexpat
  calls them, with the same sizes, and a failing call fails the parse
  where libexpat's would (D-060). The parser's own data, including the
  buffer `XML_GetBuffer` returns, is held in memory from the Rust
  allocator. After `XML_ParserReset`, the calls can differ from
  libexpat's, because the parser does not keep its internal tables as
  libexpat does.
- **Out of memory.** A failing allocation makes parsing, creating,
  resetting or configuring a parser fail as in libexpat (D-061, D-065).
  For a few small blocks the port reserves memory first and then
  allocates; if another thread takes the memory in between, the process
  can abort (D-067).
- **External entity parsers.** Inside the external entity reference
  handler, one external entity parser can be open at a time. A parser
  created outside the handler takes its parent's state at its first use
  rather than at creation, and while it is in use the parent and the
  other such parsers refuse parsing calls (D-070).
- **Unknown encodings.** The converter of an encoding described by
  `XML_SetUnknownEncodingHandler` may be called a different number of
  times than in libexpat (D-057).
- **xmlwf** is not included. libexpat's own `xmlwf` can be built against
  the drop-in library (`scripts/xmltest-check.sh`, D-072).
- **Undefined behaviour in libexpat** is not reproduced. One case is
  known: the accounting of a name cut off at the end of the buffer after
  the root element (Q-4 in `docs/DIVERGENCES.md`); it is visible only
  through libexpat's testing functions and accounting debug output.

Shared with libexpat, listed here because they matter when parsing
untrusted input:

- **Unfixed upstream security issues.** This crate follows libexpat 2.11.0
  (including its fixes for CVE-2026-115506, CVE-2026-124317 and
  CVE-2026-134703, plus the master fixes for CVE-2026-154165, CVE-2026-141595 and
  CVE-2026-141596, D-075 to D-077), and libexpat 2.11.0 still has security issues that upstream lists as
  unfixed and whose details are not public
  ([libexpat#1160](https://github.com/libexpat/libexpat/issues/1160)). One of
  them, CVE-2025-66382
  ([libexpat#1076](https://github.com/libexpat/libexpat/issues/1076)), is
  publicly described as denial of service: a crafted input of about 2 MiB
  can take tens of seconds to process. Whether this port is affected has not
  been verified, in either direction. The amplification limits count bytes,
  not time, so they do not guarantee bounded processing time. When parsing
  untrusted input, limit its size and the time spent parsing it in your
  application.
- **Amplification limits** start at libexpat 2.11.0's defaults and are
  set with the same functions. They are checked against libexpat in the
  differential tests.

Other notes:

- **Performance** was measured on one aarch64 Linux VM and once on a
  GitHub-hosted x86_64 Linux runner: the port reached 0.68x-1.24x and
  0.54x-0.99x of libexpat 2.10.0 built with clang `-O2`, slowest on UTF-16
  input (`docs/REPORT.md`, "Benchmarks"); not measured again against
  2.11.0. macOS and Windows are not
  measured.
- **MSRV:** Rust 1.99 (edition 2024).

### Rust API

The `expat` crate gives the same parser through a Rust API. It has no C
types and does no I/O, as libexpat itself does no I/O: external entities
and DTDs are read by the program and passed to the parser.

- **Events.** Each libexpat handler is a method of the `Handler` trait
  (`Handler::start_element` for `XML_SetStartElementHandler`, and so on,
  up to `Handler::skipped_entity`), and `Handler::default_data` is the
  default handler. Handlers receive UTF-8. `Parser::set_base` is
  `XML_SetBase`, and `Handler::unknown_encoding` describes any other
  encoding with an `EncodingInfo`.
- **Positions.** With `Events::position`, `Handler::position` receives
  each event's position; between calls `Parser::current_line`,
  `current_column` and `current_byte_index` give it. `Events::input_context`
  and `Events::id_attribute` enable `Handler::input_context`
  (`XML_GetInputContext`, `XML_GetCurrentByteCount`) and
  `Handler::id_attribute` (`XML_GetIdAttributeIndex`).
- **Stop and resume.** A handler stops the parse through a `Stopper`
  (`XML_StopParser`) and `Parser::resume` continues it. A suspended call
  returns `Ok(())` and `Parser::is_suspended` reports it, where libexpat
  returns `XML_STATUS_SUSPENDED`. A refused stop does not change
  `Parser::error_code`. `Parser::reset` is `XML_ParserReset`.
- **External entities.** With `Events::external_entity_ref`,
  `Handler::external_entity_ref` receives each reference and may parse
  the entity's bytes with the `ExternalParser` that
  `ExternalEntities::create` returns (`XML_ExternalEntityParserCreate`).
  `Handler::not_standalone` is `XML_SetNotStandaloneHandler`.
- **Names** follow libexpat 2.11.0 (XML 1.0 Fifth Edition).
  `Parser::set_fifth_edition_names` (D-064) is deprecated and no longer
  changes anything (D-069).
- **Out of memory** is reported by `Parser::try_with_options` at
  creation and by `ErrorCode::NoMemory` while parsing.

## Repository layout

| Path | What |
|---|---|
| `crates/expat` | the safe port, published as `expat` (`#![forbid(unsafe_code)]`, `no_std` + `alloc`) |
| `crates/expat-capi` | libexpat's C interface (`expat.h`) over `expat`, drop-in `libexpat.so.1` on Linux; not on crates.io (D-047, D-060) |
| `crates/expat-oracle` | vendored libexpat C at a pinned commit + FFI, **test-only**, not published |
| `tests/` | differential harness, upstream-derived vectors |
| `fuzz/` | cargo-fuzz targets and committed corpus |
| `benches/` | criterion benchmarks |
| `docs/` | decisions, architecture, divergences, report, state, roadmap |

## Build and verify

Requires a C compiler (for the oracle) and rustup.

```sh
cargo test --workspace            # unit, differential and vector tests
scripts/ci-local.sh               # the full CI gate locally (needs nightly for Miri/fuzz)
```

## Acknowledgements

This project is a port of libexpat, written by James Clark and maintained
over the years by Clark Cooper, Fred L. Drake, Jr., Karl Waclawek,
Sebastian Pipping and many other contributors. Every detail of its
behaviour follows libexpat's source and test suite.

The roadmap (`docs/ROADMAP.md`) follows the points in Sebastian Pipping's
post "What a rewrite of libexpat needs" (2026-11-10,
<https://blog.hartwork.org/posts/what-a-libexpat-rewrite-needs/>). Thank
you for that post and for libexpat's open development.

This project is not affiliated with or endorsed by the libexpat project.

## License

MIT, same as libexpat, of which this is a derivative work. See
[`LICENSE`](https://github.com/chemicalpeace/expat-parity/blob/main/LICENSE) and
[`NOTICE`](https://github.com/chemicalpeace/expat-parity/blob/main/NOTICE);
both are included in the published crate.
