# Expat-Parity

A memory-safe Rust port of [libexpat](https://github.com/libexpat/libexpat)
2.10.0, the stream-oriented XML parser, verified by differential testing and
fuzzing against the vendored C reference. The crate is published as `expat`.

> **Status: `0.1.0-beta.2`, experimental.** This is an early-use MVP: the
> parser core (tokenizer, prolog, content, namespaces, DTD, internal
> entities, allocation limits) is ported and compared with libexpat, but the public
> API covers only part of libexpat's (see [Limitations](#limitations)), may
> change before 0.1.0, and has not been used in production. See
> [`docs/STATE.md`](https://github.com/chemicalpeace/expat-parity/blob/main/docs/STATE.md)
> for exactly what is done.

## Laputa Systems fork

This is the laputa-systems fork of
[chemicalpeace/expat-parity](https://github.com/chemicalpeace/expat-parity),
based on upstream commit `ba46312c72`. It supplies the fleet's Expat: a
static `libexpat.a` with libexpat's headers, for
`x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` and
`aarch64-apple-darwin`.

```sh
make staticlib TARGET=x86_64-unknown-linux-musl
# target/staticlib/x86_64-unknown-linux-musl/{include,lib/libexpat.a,lib/pkgconfig/expat.pc}
PKG_CONFIG_PATH=target/staticlib/x86_64-unknown-linux-musl/lib/pkgconfig \
  pkg-config --static --cflags --libs expat
```

What the fork adds to upstream:

- `XML_GetBuffer` returns space allocated with the parser's
  `XML_Memory_Handling_Suite`, as CPython's `pyexpat` requires with
  `PyMem`. Which allocations still come from the Rust allocator, and why,
  is in D-069.
- The static library, its install layout and a check that it exports the 57
  functions CPython 3.15's `pyexpat` calls and never unwinds a panic into
  C (D-070).
- Fixes to the C checks on musl: `scripts/build-dropin.sh` keeps the shared
  library, and `trace.c` frees external entity parsers before their parent.
- `make test`, `make lint` and `make miri`, run by `.github/workflows/` on
  ubuntu-26.04, ubuntu-26.04-arm (in the fleet's musl toolchain image) and
  xcode-27. Upstream's `ci.yml`, `bench.yml`, `dropin.yml` and
  `upstream.yml` do not run here; their formatting, coverage, fuzzing,
  `cargo deny`, packaging and Windows jobs, and the weekly libexpat
  comparison in `docs/RELEASING.md`, stay upstream.

Upstream tracking: `main` follows upstream `main` by merge, through a pull
request that passes `make test`, `make lint` and `make miri`. Each fix
here that upstream could take has an issue in this repository labelled
`upstream-draft`, holding the text that would go upstream; nothing is
posted upstream without the owner's consent.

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
expat = "=0.1.0-beta.2"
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
port, which builds as a drop-in replacement for libexpat 2.10.0 on Linux:
`scripts/build-dropin.sh` produces `libexpat.so.1` and the headers, and a
program built against libexpat runs against it with `LD_LIBRARY_PATH`.
libexpat 2.10.0's own test suite (`tests/runtests`) passes against it
except 12 tests that call libexpat internals rather than `expat.h`
(`scripts/runtests-check.sh`, D-060). From 0.1.0-beta.2, prebuilt
archives for Linux x86_64 and aarch64 are attached to the GitHub
releases (D-068). The C interface is not published as a crate.

## Limitations

What `0.1.0-beta.2` does not do, or does differently from libexpat:

- **Callbacks:** nine events — start and end element, character data,
  processing instruction, comment, CDATA section start and end, namespace
  declaration start and end — and the default handler
  (`Handler::default_data`, `XML_SetDefaultHandler`), which receives the
  rest of the document as written; `Handler::event_text` gives each
  event's text for `XML_DefaultCurrent`. The XML declaration, the
  document type declaration, entity, unparsed entity, notation, element
  type and attribute-list declarations, and skipped entities have their
  own events (`Handler::xml_decl` to `Handler::skipped_entity`), with
  `Parser::set_base` for the base passed to them. Besides libexpat's
  built-in encodings (UTF-8, UTF-16, UTF-16BE, UTF-16LE, ISO-8859-1,
  US-ASCII), `Handler::unknown_encoding` describes any other encoding with
  an `EncodingInfo` (`XML_SetUnknownEncodingHandler`); its converter may
  be called a different number of times than in libexpat.
- **Positions:** the position of each event is reported to
  `Handler::position` when `Events::position` is set, and the position
  between calls is `Parser::current_line`, `current_column` and
  `current_byte_index`. With `Events::input_context`,
  `Handler::input_context` receives the event's place in the input buffer
  and its byte count (`XML_GetInputContext`, `XML_GetCurrentByteCount`;
  between calls `Parser::input_context` and `current_byte_count`), and
  with `Events::id_attribute`, `Handler::id_attribute` receives the index
  of the `ID` attribute before each start element
  (`XML_GetIdAttributeIndex`).
- **Stop and resume:** a handler stops the parse through a `Stopper`
  (`Parser::stopper`, `XML_StopParser`) and `Parser::resume` continues it
  (`XML_ResumeParser`). A suspended call returns `Ok(())` and
  `Parser::is_suspended` reports the suspension, where libexpat returns
  `XML_STATUS_SUSPENDED`. A refused stop does not change
  `Parser::error_code`. `Parser::reset` prepares the parser for another
  document (`XML_ParserReset`).
- **External entities and DTDs are not loaded by the parser.** The crate
  does no I/O. With `Events::external_entity_ref` on,
  `Handler::external_entity_ref` receives each reference and may parse
  the entity's bytes, obtained by the program, with the `ExternalParser`
  that `ExternalEntities::create` returns (`XML_ExternalEntityParserCreate`).
  Without it the parser behaves as libexpat does when no
  `XML_SetExternalEntityRefHandler` is set. `Handler::not_standalone` is
  `XML_SetNotStandaloneHandler`.
- **Amplification limits** start at libexpat 2.10.0's defaults and are set
  as in libexpat (`Parser::set_billion_laughs_maximum_amplification` and
  the other setters, or `Stopper` from inside a handler, which takes
  effect from the next token). The parser counts its allocations as
  libexpat does and refuses with `ErrorCode::NoMemory` or
  `ErrorCode::AmplificationLimitBreach` where libexpat does; this is
  checked in the differential tests, but not in production use.
- **Unfixed upstream security issues.** This crate follows libexpat 2.10.0
  (including its fix for the billion-laughs variants of CVE-2026-115506),
  and libexpat 2.10.0 still has security issues that upstream lists as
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
- **Out of memory.** While parsing, a failure of the system allocator
  makes the parse fail with `ErrorCode::NoMemory`, as in libexpat
  (D-061). Creating, resetting and configuring a parser report it too
  (`Parser::try_with_options`; through the C interface `NULL`,
  `XML_STATUS_ERROR` or `XML_FALSE`, D-065). Stable Rust has no fallible
  `Arc` or `Box` constructor: for the few small reference-count blocks and
  closures the port reserves a block of the same size first and reports
  the failure when that reservation fails (D-067). Another thread taking
  the memory between the reservation and the allocation can still make
  the process abort.
- **Performance** was measured on one aarch64 Linux VM and once on a
  GitHub-hosted x86_64 Linux runner: the port reached 0.68x-1.24x and
  0.54x-0.99x of libexpat 2.10.0 built with clang `-O2`, slowest on UTF-16
  input (`docs/REPORT.md`, "Benchmarks"). macOS and Windows are not
  measured.
- **Names** follow libexpat: the XML 1.0 Fourth Edition character
  classes, within the Basic Multilingual Plane. `Parser::set_fifth_edition_names`
  switches to the Fifth Edition rules, which also accept letters added to
  Unicode later and characters outside the BMP. This option is not part of
  libexpat, is off by default and is not available through the C interface
  (D-064).
- **MSRV:** Rust 1.99 (edition 2024).

These are deferred, with no commitment to implement them.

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
