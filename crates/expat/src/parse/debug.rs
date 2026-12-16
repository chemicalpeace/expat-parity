//! The diagnostic output of libexpat's `EXPAT_ACCOUNTING_DEBUG` and
//! `EXPAT_ENTITY_DEBUG` (`accountingReportStats`, `accountingReportDiff`,
//! `entityTrackingReportStats`; D-074).
//!
//! libexpat reads the two environment variables when a parser is created
//! and prints to `stderr`. This crate does no I/O and does not read the
//! environment: [`DebugOutput`] carries the two levels and a function that
//! receives each line, and the C interface (`expat-capi`) builds one from
//! the environment. The lines have libexpat's format, except that the
//! source location names this crate's file and line (`parse/content.rs:186`)
//! instead of `xmlparse.c`, and that the parser is the identifier given to
//! [`DebugOutput::new`] instead of the root parser's address.
//!
//! The entity statistics (`m_entity_stats`) are only kept while the entity
//! level is not 0, since nothing else reads them.

use alloc::string::String;
use alloc::sync::Arc;
use core::fmt::Write;
use core::panic::Location;

/// Where diagnostic lines go, and how much is reported.
///
/// `accounting_level` is `EXPAT_ACCOUNTING_DEBUG`: 1 reports each refusal
/// by the amplification limit, 2 also every counted token with up to 24
/// of its bytes, 3 every counted token in full. `entity_level` is
/// `EXPAT_ENTITY_DEBUG`: 1 reports each entity opened and closed and each
/// size computation, with the indentation limited to 10 levels, 2 without
/// that limit. 0 turns a kind of output off.
#[derive(Clone)]
pub struct DebugOutput {
    pub(crate) accounting_level: u64,
    pub(crate) entity_level: u64,
    pub(crate) parser_id: usize,
    pub(crate) sink: Arc<dyn Fn(&str) + Send + Sync>,
    /// `levelsAwayFromRootParser` of the parser that holds this value.
    pub(crate) level: u32,
    /// `m_entity_stats.countEverOpened`
    pub(crate) count_ever_opened: u32,
    /// `m_entity_stats.currentDepth`
    pub(crate) current_depth: u32,
    /// `m_entity_stats.maximumDepthSeen`
    pub(crate) maximum_depth_seen: u32,
}

impl core::fmt::Debug for DebugOutput {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DebugOutput")
            .field("accounting_level", &self.accounting_level)
            .field("entity_level", &self.entity_level)
            .field("parser_id", &self.parser_id)
            .finish_non_exhaustive()
    }
}

impl DebugOutput {
    /// Output at the given levels to `sink`, which receives each line with
    /// its `'\n'`. `parser_id` stands where libexpat prints the root
    /// parser's address (the C interface passes the handle).
    pub fn new(
        accounting_level: u64,
        entity_level: u64,
        parser_id: usize,
        sink: Arc<dyn Fn(&str) + Send + Sync>,
    ) -> Self {
        DebugOutput {
            accounting_level,
            entity_level,
            parser_id,
            sink,
            level: 0,
            count_ever_opened: 0,
            current_depth: 0,
            maximum_depth_seen: 0,
        }
    }

    /// The same output with the entity statistics back at 0 (what a
    /// reset parser starts with).
    pub(crate) fn fresh(&self) -> Self {
        DebugOutput::new(
            self.accounting_level,
            self.entity_level,
            self.parser_id,
            self.sink.clone(),
        )
    }

    fn emit(&self, line: &str) {
        (self.sink)(line);
    }
}

/// `file:line` of a source location, the path relative to the crate's
/// `src` directory (`parse/content.rs:186`).
pub(crate) fn where_<'a>(loc: &Location<'a>) -> (&'a str, u32) {
    let file = loc.file();
    let short = file
        .rfind("src/")
        .and_then(|i| file.get(i + 4..))
        .unwrap_or(file);
    (short, loc.line())
}

/// `unsignedCharToPrintable`.
fn push_printable(out: &mut String, c: u8) {
    match c {
        0 => out.push_str("\\0"),
        9 => out.push_str("\\t"),
        10 => out.push_str("\\n"),
        13 => out.push_str("\\r"),
        b'"' => out.push_str("\\\""),
        b'\\' => out.push_str("\\\\"),
        0x20..=0x7E => out.push(char::from(c)),
        _ => {
            let _ = write!(out, "\\x{c:X}");
        }
    }
}

/// The accounting counters a report shows.
pub(crate) struct Counts {
    pub direct: u64,
    pub indirect: u64,
    pub amplification: f32,
}

/// `accountingReportStats` without its line ending.
fn push_stats(out: &mut String, d: &DebugOutput, c: &Counts, epilog: &str) {
    let _ = write!(
        out,
        "expat: Accounting({:#x}): Direct {:>10}, indirect {:>10}, amplification {:>8.2}{}",
        d.parser_id,
        c.direct,
        c.indirect,
        f64::from(c.amplification),
        epilog
    );
}

/// `accountingOnAbort`: the counters when the amplification limit stops
/// the parse at `loc` (`c.indirect` already includes the bytes that would
/// have been charged).
pub(crate) fn report_abort(d: &DebugOutput, c: &Counts, loc: &Location<'_>) {
    if d.accounting_level == 0 {
        return;
    }
    let mut out = String::new();
    push_stats(&mut out, d, c, " ABORTING");
    let (file, line) = where_(loc);
    let _ = writeln!(out, " ({file}:{line})");
    d.emit(&out);
}

/// `accountingReportStats(rootParser, "", 0, 0)` followed by
/// `accountingReportDiff`: one counted token (`bytes`, counted as
/// `direct` or as expansion) at level 2 and up.
pub(crate) fn report_diff(d: &DebugOutput, c: &Counts, bytes: &[u8], len: usize, direct: bool, loc: &Location<'_>) {
    if d.accounting_level < 2 {
        return;
    }
    let mut out = String::new();
    push_stats(&mut out, d, c, "");
    let (file, line) = where_(loc);
    let _ = write!(
        out,
        " (+{:>6} bytes {}|{}, {}:{}) {:10}\"",
        len,
        if direct { "DIR" } else { "EXP" },
        d.level,
        file,
        line,
        ""
    );
    const CONTEXT: usize = 10;
    const ELLIPSIS: &str = "[..]";
    if d.accounting_level >= 3 || bytes.len() <= CONTEXT + ELLIPSIS.len() + CONTEXT {
        for &b in bytes {
            push_printable(&mut out, b);
        }
    } else {
        for &b in bytes.get(..CONTEXT).unwrap_or_default() {
            push_printable(&mut out, b);
        }
        out.push_str(ELLIPSIS);
        for &b in bytes.get(bytes.len() - CONTEXT..).unwrap_or_default() {
            push_printable(&mut out, b);
        }
    }
    out.push_str("\"\n");
    d.emit(&out);
}

/// What `entityTrackingReportStats` shows of an entity.
pub(crate) struct EntityView<'a> {
    pub name: &'a [u8],
    pub is_param: bool,
    pub scanned: usize,
    pub text_len: usize,
    pub expanded: u64,
}

/// `entityTrackingReportStats`.
pub(crate) fn report_entity(d: &DebugOutput, e: &EntityView<'_>, action: &str, loc: &Location<'_>) {
    if d.entity_level == 0 {
        return;
    }
    const MAX_LIMITED_DEPTH: i64 = 10;
    let limiting_wanted = d.entity_level < 2;
    let candidate = i64::from(d.current_depth) - 1;
    let limiting_needed = limiting_wanted && candidate > MAX_LIMITED_DEPTH;
    let ellipsis = if limiting_needed { " [..] " } else { "" };
    let indent = if limiting_needed { MAX_LIMITED_DEPTH - 2 } else { candidate };
    // C's `%*s` with a negative width pads to the absolute value.
    let width = usize::try_from(indent.unsigned_abs().saturating_mul(2)).unwrap_or(0);
    let confidence = if e.scanned == e.text_len { "!" } else { "?" };
    let (file, line) = where_(loc);
    let mut out = String::new();
    let _ = write!(
        out,
        "expat: Entities({:#x}): Count {:>9}, depth {:>2}/{:>2} {:width$}{}{}",
        d.parser_id,
        d.count_ever_opened,
        d.current_depth,
        d.maximum_depth_seen,
        "",
        ellipsis,
        if e.is_param { "%" } else { "&" },
    );
    out.push_str(&String::from_utf8_lossy(e.name));
    let _ = writeln!(
        out,
        "; {} scanned {}/{}, expanded {}{} ({}:{})",
        action, e.scanned, e.text_len, e.expanded, confidence, file, line
    );
    d.emit(&out);
}

/// `entityTrackingOnOpen`'s counting.
pub(crate) fn count_open(d: &mut DebugOutput) {
    d.count_ever_opened = d.count_ever_opened.wrapping_add(1);
    count_deeper(d);
}

/// One level deeper (`currentDepth++` and the maximum).
pub(crate) fn count_deeper(d: &mut DebugOutput) {
    d.current_depth = d.current_depth.wrapping_add(1);
    if d.current_depth > d.maximum_depth_seen {
        d.maximum_depth_seen = d.maximum_depth_seen.wrapping_add(1);
    }
}

/// One level back (`currentDepth--`).
pub(crate) fn count_shallower(d: &mut DebugOutput) {
    d.current_depth = d.current_depth.wrapping_sub(1);
}
