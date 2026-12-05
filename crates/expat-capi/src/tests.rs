//! Calls through the C interface from Rust: handler wiring, user data,
//! calls from inside a handler, argument checks. The comparison with
//! libexpat itself is `scripts/capi-check.sh` (a C program built once
//! against libexpat and once against this library).

// reason: a panic is the assertion mechanism in tests (D-011).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

/// Events recorded by the test handlers, reached through the user data.
#[derive(Default)]
struct Log {
    lines: Vec<String>,
    parser: XML_Parser,
    nested_parse: Option<XML_Status>,
}

fn text(s: *const XML_Char) -> String {
    if s.is_null() {
        return "NULL".into();
    }
    // SAFETY: the library passes NUL-terminated strings or NULL.
    unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
}

/// # Safety
///
/// `arg` is the `Log` set as user data.
unsafe fn log<'a>(arg: *mut c_void) -> &'a mut Log {
    // SAFETY: every test sets a live `Log` as the handler argument.
    unsafe { &mut *arg.cast::<Log>() }
}

unsafe extern "C" fn on_start(arg: *mut c_void, name: *const XML_Char, atts: *mut *const XML_Char) {
    // SAFETY: test contract.
    let log = unsafe { log(arg) };
    let mut line = format!("start {}", text(name));
    let mut i = 0;
    loop {
        // SAFETY: `atts` is NULL-terminated.
        let a = unsafe { *atts.add(i) };
        if a.is_null() {
            break;
        }
        line.push(' ');
        line.push_str(&text(a));
        i += 1;
    }
    // SAFETY: the parser is live during its own parse.
    let n = unsafe { XML_GetSpecifiedAttributeCount(log.parser) };
    line.push_str(&format!(" [{n}]"));
    log.lines.push(line);
}

unsafe extern "C" fn on_end(arg: *mut c_void, name: *const XML_Char) {
    // SAFETY: test contract.
    unsafe { log(arg) }
        .lines
        .push(format!("end {}", text(name)));
}

unsafe extern "C" fn on_chars(arg: *mut c_void, s: *const XML_Char, len: c_int) {
    // SAFETY: `s` is valid for `len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(s.cast::<u8>(), len as usize) };
    // SAFETY: test contract.
    let log = unsafe { log(arg) };
    let t = String::from_utf8_lossy(bytes);
    match log.lines.last_mut() {
        Some(l) if l.starts_with("chars ") => l.push_str(&t),
        _ => log.lines.push(format!("chars {t}")),
    }
}

unsafe extern "C" fn on_pi(arg: *mut c_void, target: *const XML_Char, data: *const XML_Char) {
    // SAFETY: test contract.
    unsafe { log(arg) }
        .lines
        .push(format!("pi {} {}", text(target), text(data)));
}

unsafe extern "C" fn on_comment(arg: *mut c_void, data: *const XML_Char) {
    // SAFETY: test contract.
    unsafe { log(arg) }
        .lines
        .push(format!("comment {}", text(data)));
}

unsafe extern "C" fn on_cdata_start(arg: *mut c_void) {
    // SAFETY: test contract.
    unsafe { log(arg) }.lines.push("cdata(".into());
}

unsafe extern "C" fn on_cdata_end(arg: *mut c_void) {
    // SAFETY: test contract.
    unsafe { log(arg) }.lines.push(")cdata".into());
}

unsafe extern "C" fn on_ns_start(arg: *mut c_void, prefix: *const XML_Char, uri: *const XML_Char) {
    // SAFETY: test contract.
    unsafe { log(arg) }
        .lines
        .push(format!("ns {} {}", text(prefix), text(uri)));
}

unsafe extern "C" fn on_ns_end(arg: *mut c_void, prefix: *const XML_Char) {
    // SAFETY: test contract.
    unsafe { log(arg) }
        .lines
        .push(format!("/ns {}", text(prefix)));
}

/// Tries to parse and to free the parser from inside a handler.
unsafe extern "C" fn on_start_nested(
    arg: *mut c_void,
    _: *const XML_Char,
    _: *mut *const XML_Char,
) {
    // SAFETY: test contract.
    let log = unsafe { log(arg) };
    // SAFETY: the parser is live; both calls are refused while it runs.
    unsafe {
        log.nested_parse = Some(XML_Parse(log.parser, c"<x/>".as_ptr(), 4, 1));
        XML_ParserFree(log.parser);
        log.lines.push(format!(
            "inside line={} col={} byte={}",
            XML_GetCurrentLineNumber64(log.parser),
            XML_GetCurrentColumnNumber64(log.parser),
            XML_GetCurrentByteIndex64(log.parser)
        ));
    }
}

fn all_handlers(p: XML_Parser) {
    // SAFETY: `p` is live; the handlers have the expat.h types.
    unsafe {
        XML_SetElementHandler(p, Some(on_start), Some(on_end));
        XML_SetCharacterDataHandler(p, Some(on_chars));
        XML_SetProcessingInstructionHandler(p, Some(on_pi));
        XML_SetCommentHandler(p, Some(on_comment));
        XML_SetCdataSectionHandler(p, Some(on_cdata_start), Some(on_cdata_end));
        XML_SetNamespaceDeclHandler(p, Some(on_ns_start), Some(on_ns_end));
    }
}

fn parse(p: XML_Parser, doc: &[u8], is_final: bool) -> XML_Status {
    let len = c_int::try_from(doc.len()).expect("test documents are small");
    // SAFETY: `p` is live and `doc` is valid for `len` bytes.
    unsafe { XML_Parse(p, doc.as_ptr().cast(), len, c_int::from(is_final)) }
}

#[test]
fn events_reach_the_c_handlers() {
    // SAFETY: NULL selects the default encoding.
    let p = unsafe { XML_ParserCreateNS(std::ptr::null(), b'|' as c_char) };
    let mut log = Log {
        parser: p,
        ..Log::default()
    };
    // SAFETY: `p` is live and `log` outlives the parse.
    unsafe { XML_SetUserData(p, (&raw mut log).cast()) };
    all_handlers(p);
    let doc = b"<?go now?><r xmlns:a='urn:a' a:k='v' n='1'><!--c-->t<![CDATA[x]]></r>";
    assert_eq!(parse(p, doc, true), XML_STATUS_OK);
    assert_eq!(
        log.lines,
        [
            "pi go now",
            "ns a urn:a",
            "start r urn:a|k v n 1 [4]",
            "comment c",
            "chars t",
            "cdata(",
            "chars x",
            ")cdata",
            "end r",
            "/ns a",
        ]
    );
    // SAFETY: `p` is live; the user data macro reads the first field.
    unsafe {
        assert_eq!(*(p as *const *mut c_void), (&raw mut log).cast());
        assert_eq!(XML_GetCurrentLineNumber(p), 1);
        XML_ParserFree(p);
    }
}

#[test]
fn buffer_pieces_reach_the_c_handlers() {
    // SAFETY: NULL selects the default encoding.
    let p = unsafe { XML_ParserCreate(std::ptr::null()) };
    let mut log = Log {
        parser: p,
        ..Log::default()
    };
    // SAFETY: `p` is live and `log` outlives the parse.
    unsafe { XML_SetUserData(p, (&raw mut log).cast()) };
    all_handlers(p);
    let doc = b"<r><!--c-->text<![CDATA[x]]></r>";
    for (i, piece) in doc.chunks(5).enumerate() {
        let len = c_int::try_from(piece.len()).unwrap();
        let last = c_int::from((i + 1) * 5 >= doc.len());
        // SAFETY: `p` is live and not inside a handler.
        let space = unsafe { XML_GetBuffer(p, len) }.cast::<u8>();
        assert!(!space.is_null());
        // SAFETY: the space holds `len` bytes until the next call on `p`.
        unsafe { std::ptr::copy_nonoverlapping(piece.as_ptr(), space, piece.len()) };
        // SAFETY: `p` is live.
        assert_eq!(unsafe { XML_ParseBuffer(p, len, last) }, XML_STATUS_OK);
    }
    assert_eq!(log.lines.first().map(String::as_str), Some("start r [0]"));
    assert_eq!(log.lines.last().map(String::as_str), Some("end r"));
    // SAFETY: `p` is live; a NULL handle is accepted.
    unsafe {
        assert!(XML_GetBuffer(p, 1).is_null());
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::Finished));
        assert!(XML_GetBuffer(std::ptr::null_mut(), 1).is_null());
        assert_eq!(
            XML_ParseBuffer(std::ptr::null_mut(), 0, 1),
            XML_STATUS_ERROR
        );
        XML_ParserFree(p);
    }
}

unsafe extern "C" fn on_start_suspend(
    arg: *mut c_void,
    name: *const XML_Char,
    _atts: *mut *const XML_Char,
) {
    // SAFETY: test contract.
    let log = unsafe { log(arg) };
    log.lines.push(format!("start {}", text(name)));
    // SAFETY: the parser is live during its own parse.
    unsafe {
        assert_eq!(XML_StopParser(log.parser, 1), XML_STATUS_OK);
        assert_eq!(XML_ResumeParser(log.parser), XML_STATUS_ERROR);
    }
}

#[test]
fn stop_and_resume_through_the_c_functions() {
    // SAFETY: NULL selects the default encoding.
    let p = unsafe { XML_ParserCreate(std::ptr::null()) };
    let mut log = Log {
        parser: p,
        ..Log::default()
    };
    // SAFETY: `p` is live and `log` outlives the parse; a NULL handle is
    // accepted.
    unsafe {
        XML_SetUserData(p, (&raw mut log).cast());
        XML_SetStartElementHandler(p, Some(on_start_suspend));
        assert_eq!(XML_StopParser(p, 1), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::NotStarted));
        let doc = b"<a><b/></a>";
        assert_eq!(
            XML_Parse(p, doc.as_ptr().cast(), 11, 1),
            XML_STATUS_SUSPENDED
        );
        assert_eq!(XML_ResumeParser(p), XML_STATUS_SUSPENDED);
        assert_eq!(XML_ResumeParser(p), XML_STATUS_OK);
        assert_eq!(XML_ResumeParser(p), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::NotSuspended));
        assert_eq!(XML_StopParser(std::ptr::null_mut(), 0), XML_STATUS_ERROR);
        assert_eq!(XML_ResumeParser(std::ptr::null_mut()), XML_STATUS_ERROR);
        XML_ParserFree(p);
    }
    assert_eq!(log.lines, ["start a", "start b"]);
}

#[test]
fn errors_and_positions_match_the_rust_api() {
    // SAFETY: NULL selects the default encoding.
    let p = unsafe { XML_ParserCreate(std::ptr::null()) };
    assert_eq!(parse(p, b"<a>\n  <b></c>", true), XML_STATUS_ERROR);
    let mut q = Parser::new([0; 16]);
    let e = q.parse(b"<a>\n  <b></c>", true).unwrap_err();
    // SAFETY: `p` is live.
    unsafe {
        assert_eq!(XML_GetErrorCode(p), error(e.code()));
        assert_eq!(XML_GetCurrentLineNumber64(p), e.line());
        assert_eq!(XML_GetCurrentColumnNumber64(p), e.column());
        assert_eq!(XML_GetCurrentByteIndex64(p), e.byte_index());
        assert_eq!(text(XML_ErrorString(XML_GetErrorCode(p))), "mismatched tag");
        XML_ParserFree(p);
    }
}

#[test]
fn calls_from_inside_a_handler_are_refused_and_positions_answered() {
    // SAFETY: NULL selects the default encoding.
    let p = unsafe { XML_ParserCreate(std::ptr::null()) };
    let mut log = Log {
        parser: p,
        ..Log::default()
    };
    // SAFETY: `p` is live and `log` outlives the parse.
    unsafe {
        XML_SetUserData(p, (&raw mut log).cast());
        XML_SetStartElementHandler(p, Some(on_start_nested));
    }
    assert_eq!(parse(p, b"<a/>", true), XML_STATUS_OK);
    assert_eq!(log.nested_parse, Some(XML_STATUS_ERROR));
    // The position functions answer with the position of the event.
    assert_eq!(log.lines, ["inside line=1 col=0 byte=0"]);
    // SAFETY: the parser survived the refused free.
    unsafe {
        assert_eq!(XML_GetErrorCode(p), XML_ERROR_NONE);
        XML_ParserFree(p);
    }
}

#[test]
fn parser_as_handler_argument() {
    unsafe extern "C" fn on_end_parser(arg: *mut c_void, _: *const XML_Char) {
        // SAFETY: the argument is the parser, whose user data is a `Log`.
        unsafe { log(XML_GetUserDataForTest(arg.cast())) }
            .lines
            .push("end via parser".into());
    }
    /// `XML_GetUserData` (a macro in expat.h).
    unsafe fn XML_GetUserDataForTest(p: XML_Parser) -> *mut c_void {
        // SAFETY: `user_data` is the first field of the handle.
        unsafe { *(p as *const *mut c_void) }
    }
    // SAFETY: NULL selects the default encoding.
    let p = unsafe { XML_ParserCreate(std::ptr::null()) };
    let mut log = Log::default();
    // SAFETY: `p` is live and `log` outlives the parse.
    unsafe {
        XML_SetUserData(p, (&raw mut log).cast());
        XML_UseParserAsHandlerArg(p);
        XML_SetEndElementHandler(p, Some(on_end_parser));
    }
    assert_eq!(parse(p, b"<a/>", true), XML_STATUS_OK);
    assert_eq!(log.lines, ["end via parser"]);
    // SAFETY: `p` is live.
    unsafe { XML_ParserFree(p) };
}

#[test]
fn argument_checks() {
    // SAFETY: NULL handles and NULL data are accepted by contract.
    unsafe {
        let null = std::ptr::null_mut();
        assert_eq!(XML_Parse(null, std::ptr::null(), 0, 1), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(null), error(ErrorCode::InvalidArgument));
        assert_eq!(XML_GetSpecifiedAttributeCount(null), -1);
        assert_eq!(XML_GetCurrentByteIndex(null), -1);
        XML_ParserFree(null);

        let p = XML_ParserCreate(std::ptr::null());
        assert_eq!(XML_Parse(p, std::ptr::null(), 1, 0), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::InvalidArgument));
        assert_eq!(XML_Parse(p, c"<a/>".as_ptr(), -1, 0), XML_STATUS_ERROR);
        // The parser itself is unaffected, as in libexpat.
        assert_eq!(XML_Parse(p, std::ptr::null(), 0, 0), XML_STATUS_OK);
        assert_eq!(XML_Parse(p, c"<a/>".as_ptr(), 4, 1), XML_STATUS_OK);
        XML_ParserFree(p);
    }
}

#[test]
fn error_strings_and_version() {
    assert!(XML_ErrorString(XML_ERROR_NONE).is_null());
    assert!(XML_ErrorString(1000).is_null());
    for code in 1..=64u32 {
        if let Some(c) = ErrorCode::from_c(code) {
            assert_eq!(text(XML_ErrorString(error(c))), c.description());
        }
    }
    assert_eq!(text(XML_ExpatVersion()), "expat_2.10.0");
    assert_eq!(
        XML_ExpatVersionInfo(),
        XML_Expat_Version {
            major: 2,
            minor: 10,
            micro: 0
        }
    );
}

/// Parses `<x>t</x>` for each external entity in a parser it creates, and
/// frees that parser in the handler unless the user data's `Log` was
/// marked to keep it (`nested_parse` set).
unsafe extern "C" fn on_external(
    parser: XML_Parser,
    context: *const XML_Char,
    _base: *const XML_Char,
    system_id: *const XML_Char,
    _public_id: *const XML_Char,
) -> c_int {
    // SAFETY: test contract; the user data is a `Log`.
    let user = unsafe { (*parser).user_data.get() };
    // SAFETY: as above.
    let log = unsafe { log(user) };
    log.lines
        .push(format!("external {} {}", text(context), text(system_id)));
    // SAFETY: called from the reference handler of `parser`.
    let child = unsafe { XML_ExternalEntityParserCreate(parser, context, std::ptr::null()) };
    assert!(!child.is_null());
    // SAFETY: a second child while the first is open is refused.
    let second = unsafe { XML_ExternalEntityParserCreate(parser, context, std::ptr::null()) };
    assert!(second.is_null());
    let status = parse(child, b"<x>t</x>", true);
    // The child's handlers borrowed the `Log` again: take it anew.
    // SAFETY: as above; no other borrow of it is live.
    let log = unsafe { self::log(user) };
    log.lines.push(format!("child {status}"));
    if log.nested_parse.is_some() {
        log.parser = child;
    } else {
        // SAFETY: `child` is live and not running.
        unsafe { XML_ParserFree(child) };
    }
    status
}

#[test]
fn several_external_entity_parsers_outside_a_handler() {
    // SAFETY: plain creation; every handle is freed once below.
    unsafe {
        let p = XML_ParserCreate(std::ptr::null());
        assert_eq!(parse(p, b"<!DOCTYPE a [<!ENTITY e 'v'>]><a>", false), XML_STATUS_OK);
        let one = XML_ExternalEntityParserCreate(p, std::ptr::null(), std::ptr::null());
        let two = XML_ExternalEntityParserCreate(p, std::ptr::null(), std::ptr::null());
        assert!(!one.is_null() && !two.is_null());
        // Neither has taken `p` yet, so `p` still parses.
        assert_eq!(parse(p, b"&e;", false), XML_STATUS_OK);
        assert_eq!(parse(one, b"<!ELEMENT x ANY>", false), XML_STATUS_OK);
        // `one` holds `p` until it is freed.
        assert_eq!(parse(two, b"<!ELEMENT y ANY>", true), XML_STATUS_ERROR);
        assert_eq!(parse(p, b"</a>", true), XML_STATUS_ERROR);
        assert_eq!(parse(one, b"<!ENTITY f 'w'>", true), XML_STATUS_OK);
        XML_ParserFree(one);
        assert_eq!(parse(two, b"<!ELEMENT y ANY>", true), XML_STATUS_OK);
        XML_ParserFree(two);
        assert_eq!(parse(p, b"</a>", true), XML_STATUS_OK);
        XML_ParserFree(p);
    }
}

#[test]
fn freeing_the_parent_closes_its_unused_external_entity_parsers() {
    // SAFETY: plain creation; every handle is freed once below.
    unsafe {
        let p = XML_ParserCreate(std::ptr::null());
        let one = XML_ExternalEntityParserCreate(p, std::ptr::null(), std::ptr::null());
        let two = XML_ExternalEntityParserCreate(p, std::ptr::null(), std::ptr::null());
        assert!(!one.is_null() && !two.is_null());
        XML_ParserFree(one);
        XML_ParserFree(p);
        assert_eq!(parse(two, b"<!ELEMENT y ANY>", true), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(two), error(ErrorCode::Finished));
        XML_ParserFree(two);
    }
}

#[test]
fn external_entities_through_the_c_functions() {
    for keep in [false, true] {
        let mut log = Log {
            nested_parse: keep.then_some(XML_STATUS_OK),
            ..Log::default()
        };
        // SAFETY: plain creation and setup; the log outlives the parser.
        let p = unsafe { XML_ParserCreate(std::ptr::null()) };
        // SAFETY: as above.
        unsafe {
            XML_SetUserData(p, std::ptr::from_mut(&mut log).cast());
            XML_SetElementHandler(p, Some(on_start), Some(on_end));
            XML_SetExternalEntityRefHandler(p, Some(on_external));
        }
        // SAFETY: `p` is live.
        let outside =
            unsafe { XML_ExternalEntityParserCreate(p, std::ptr::null(), std::ptr::null()) };
        assert!(!outside.is_null());
        // SAFETY: `outside` is live and not running.
        unsafe { XML_ParserFree(outside) };
        let doc = b"<!DOCTYPE a [<!ENTITY e SYSTEM 'e.xml'>]><a>&e;</a>";
        assert_eq!(parse(p, doc, true), XML_STATUS_OK);
        assert_eq!(
            log.lines,
            [
                "start a [-1]",
                "external e e.xml",
                "start x [-1]",
                "end x",
                "child 1",
                "end a"
            ]
        );
        if keep {
            // The child the handler kept was closed when the handler returned.
            let child = log.parser;
            assert_eq!(parse(child, b"", true), XML_STATUS_ERROR);
            // SAFETY: `child` is live.
            let code = unsafe { XML_GetErrorCode(child) };
            assert_eq!(code, error(ErrorCode::Finished));
            // SAFETY: as above.
            unsafe { XML_ParserFree(child) };
        }
        // SAFETY: `p` is live and not running.
        unsafe { XML_ParserFree(p) };
    }
}

#[test]
fn input_context_and_byte_count_between_calls() {
    // SAFETY: `NULL` is accepted by every function below.
    unsafe {
        assert_eq!(XML_GetCurrentByteCount(std::ptr::null_mut()), 0);
        assert_eq!(XML_GetIdAttributeIndex(std::ptr::null_mut()), -1);
        let none = XML_GetInputContext(
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        assert!(none.is_null());
    }
    // SAFETY: plain creation; the parser is freed at the end.
    let p = unsafe { XML_ParserCreate(std::ptr::null()) };
    let (mut offset, mut size) = (-7, -7);
    // SAFETY: `p` is live and the two locals are valid for a write.
    let before = unsafe { XML_GetInputContext(p, &mut offset, &mut size) };
    assert!(before.is_null());
    assert_eq!((offset, size), (-7, -7));
    assert_eq!(parse(p, b"<a><b", false), XML_STATUS_OK);
    // SAFETY: as above.
    let buf = unsafe { XML_GetInputContext(p, &mut offset, &mut size) };
    assert!(!buf.is_null());
    let len = usize::try_from(size).unwrap();
    // SAFETY: libexpat's contract: `size` bytes from `buf` are readable
    // until the parser next reads input.
    let bytes = unsafe { std::slice::from_raw_parts(buf.cast::<u8>(), len) };
    assert_eq!(&bytes[usize::try_from(offset).unwrap()..], b"<b");
    // SAFETY: `p` is live.
    unsafe {
        assert_eq!(XML_GetIdAttributeIndex(p), -1);
        XML_ParserFree(p);
    }
}

#[test]
fn unknown_encodings_through_the_c_functions() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RELEASED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn release(_: *mut c_void) {
        RELEASED.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn convert(_: *mut c_void, s: *const c_char) -> c_int {
        // SAFETY: the parser passes the two bytes of a sequence.
        let b = unsafe { *s.add(1).cast::<u8>() };
        0x100 + c_int::from(b & 0x3f)
    }
    unsafe extern "C" fn handler(
        _: *mut c_void,
        name: *const XML_Char,
        info: *mut XML_Encoding,
    ) -> c_int {
        // SAFETY: the parser passes a valid name and `XML_Encoding`.
        let (name, info) = unsafe { (CStr::from_ptr(name), &mut *info) };
        if info.map.iter().any(|&m| m != -1) {
            return XML_STATUS_ERROR as c_int;
        }
        for (m, b) in info.map.iter_mut().zip(0..) {
            *m = if b < 0x80 { b } else { -2 };
        }
        info.convert = Some(convert);
        info.release = Some(release);
        c_int::from(name.to_bytes() == b"x-two")
    }
    let mut log = Log::default();
    // SAFETY: the name is NUL-terminated; the handlers fit their types and
    // `log` outlives the parser.
    let p = unsafe {
        let p = XML_ParserCreate(c"x-two".as_ptr());
        XML_SetUserData(p, (&raw mut log).cast());
        XML_SetUnknownEncodingHandler(p, Some(handler), std::ptr::null_mut());
        XML_SetCharacterDataHandler(p, Some(on_chars));
        p
    };
    assert_eq!(parse(p, b"<a>\xc1\x81</a>", true), XML_STATUS_OK);
    assert_eq!(RELEASED.load(Ordering::SeqCst), 0);
    // SAFETY: `p` is live and not parsing.
    assert_eq!(unsafe { XML_ParserReset(p, c"x-other".as_ptr()) }, 1);
    assert_eq!(RELEASED.load(Ordering::SeqCst), 1);
    // SAFETY: as above; the handler is kept by the reset.
    unsafe { XML_SetUserData(p, (&raw mut log).cast()) };
    assert_eq!(parse(p, b"<a/>", true), XML_STATUS_ERROR);
    // SAFETY: `p` is live.
    let code = unsafe { XML_GetErrorCode(p) };
    assert_eq!(code, error(ErrorCode::UnknownEncoding));
    // A refused encoding is released at once.
    assert_eq!(RELEASED.load(Ordering::SeqCst), 2);
    // SAFETY: as above.
    unsafe { XML_ParserReset(p, c"x-two".as_ptr()) };
    assert_eq!(parse(p, b"<a/>", true), XML_STATUS_OK);
    // SAFETY: `p` is live and not parsing.
    unsafe { XML_ParserFree(p) };
    assert_eq!(RELEASED.load(Ordering::SeqCst), 3);
    assert_eq!(log.lines, ["chars \u{101}"]);
}

#[derive(Default)]
struct SuiteBlocks {
    live: Vec<(usize, usize)>,
    stray_pointer: bool,
    refuse_all: bool,
    refuse_realloc_of: usize,
}

thread_local! {
    static SUITE_BLOCKS: RefCell<SuiteBlocks> = RefCell::new(SuiteBlocks::default());
    static PANIC_ON_ENTRY: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn on_entry() {
    assert!(!PANIC_ON_ENTRY.get(), "injected panic inside an exported function");
}

unsafe extern "C" fn tracked_malloc(size: usize) -> *mut c_void {
    if SUITE_BLOCKS.with_borrow(|b| b.refuse_all) {
        return std::ptr::null_mut();
    }
    let size = size.max(1);
    // SAFETY: the C library's `malloc` accepts any size.
    let block = unsafe { malloc(size) };
    if !block.is_null() {
        SUITE_BLOCKS.with_borrow_mut(|b| b.live.push((block.addr(), size)));
    }
    block
}

unsafe extern "C" fn tracked_realloc(block: *mut c_void, size: usize) -> *mut c_void {
    if block.is_null() {
        // SAFETY: a `NULL` block makes `realloc` a `malloc`.
        return unsafe { tracked_malloc(size) };
    }
    let (index, refused) = SUITE_BLOCKS.with_borrow(|b| {
        let index = b.live.iter().position(|&(start, _)| start == block.addr());
        (index, b.refuse_all || b.refuse_realloc_of == block.addr())
    });
    let Some(index) = index else {
        SUITE_BLOCKS.with_borrow_mut(|b| b.stray_pointer = true);
        return std::ptr::null_mut();
    };
    if refused {
        return std::ptr::null_mut();
    }
    let size = size.max(1);
    // SAFETY: `block` is live and came from this suite's `malloc`.
    let moved = unsafe { realloc(block, size) };
    if !moved.is_null() {
        SUITE_BLOCKS.with_borrow_mut(|b| b.live[index] = (moved.addr(), size));
    }
    moved
}

unsafe extern "C" fn tracked_free(block: *mut c_void) {
    if block.is_null() {
        return;
    }
    let index =
        SUITE_BLOCKS.with_borrow(|b| b.live.iter().position(|&(start, _)| start == block.addr()));
    let Some(index) = index else {
        SUITE_BLOCKS.with_borrow_mut(|b| b.stray_pointer = true);
        return;
    };
    SUITE_BLOCKS.with_borrow_mut(|b| b.live.swap_remove(index));
    // SAFETY: `block` is live, came from this suite and is freed once.
    unsafe { free(block) };
}

fn suite_owns(pointer: *mut c_void, len: usize) -> bool {
    SUITE_BLOCKS.with_borrow(|b| {
        b.live.iter().any(|&(start, size)| {
            pointer
                .addr()
                .checked_sub(start)
                .is_some_and(|offset| offset < size && len <= size - offset)
        })
    })
}

#[test]
fn input_buffer_comes_from_the_supplied_suite() {
    let suite = XML_Memory_Handling_Suite {
        malloc_fcn: Some(tracked_malloc),
        realloc_fcn: Some(tracked_realloc),
        free_fcn: Some(tracked_free),
    };
    let doc = b"<root>ok</root>";
    let doc_len = c_int::try_from(doc.len()).expect("the document is small");
    // SAFETY: `suite` holds three functions that behave as `malloc`,
    // `realloc` and `free`; every parser is live where it is used and each
    // buffer is written within the length requested for it.
    unsafe {
        let p = XML_ParserCreate_MM(std::ptr::null(), &raw const suite, std::ptr::null());
        assert!(!p.is_null());

        let child = XML_ExternalEntityParserCreate(p, std::ptr::null(), std::ptr::null());
        assert!(!child.is_null());
        assert!(suite_owns(XML_GetBuffer(child, 8), 8), "external parser buffer");
        XML_ParserFree(child);

        SUITE_BLOCKS.with_borrow_mut(|b| b.refuse_all = true);
        assert!(XML_GetBuffer(p, c_int::MAX).is_null());
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::NoMemory));
        SUITE_BLOCKS.with_borrow_mut(|b| b.refuse_all = false);

        assert!(suite_owns(XML_GetBuffer(p, 0), 1), "zero-length request");
        assert!(suite_owns(XML_GetBuffer(p, 8), 8), "first request");
        let buffer = XML_GetBuffer(p, 4096);
        assert!(suite_owns(buffer, 4096), "grown buffer");

        SUITE_BLOCKS.with_borrow_mut(|b| b.refuse_realloc_of = buffer.addr());
        assert!(XML_GetBuffer(p, 1 << 20).is_null());
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::NoMemory));
        assert!(suite_owns(buffer, 4096), "a refused growth keeps the old buffer");
        SUITE_BLOCKS.with_borrow_mut(|b| b.refuse_realloc_of = 0);

        std::ptr::copy_nonoverlapping(doc.as_ptr(), buffer.cast::<u8>(), doc.len());
        assert_eq!(XML_ParseBuffer(p, doc_len, 1), XML_STATUS_OK);

        assert_eq!(XML_ParserReset(p, std::ptr::null()), 1);
        let buffer = XML_GetBuffer(p, doc_len);
        assert!(suite_owns(buffer, doc.len()), "buffer after a reset");
        std::ptr::copy_nonoverlapping(doc.as_ptr(), buffer.cast::<u8>(), doc.len());
        assert_eq!(XML_ParseBuffer(p, doc_len, 1), XML_STATUS_OK);
        XML_ParserFree(p);
    }
    SUITE_BLOCKS.with_borrow(|b| {
        assert!(!b.stray_pointer, "a pointer the suite did not allocate came back to it");
        assert_eq!(b.live, [], "blocks left allocated after XML_ParserFree");
    });
}

#[test]
fn parse_buffer_continues_where_the_last_one_stopped() {
    let doc = b"<a>1</a>";
    // SAFETY: `p` is live where it is used and the buffer is written within
    // the length requested for it.
    unsafe {
        let p = XML_ParserCreate(std::ptr::null());
        assert_eq!(XML_ParseBuffer(p, 0, 0), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::NoBuffer));
        let buffer = XML_GetBuffer(p, c_int::try_from(doc.len()).expect("small"));
        assert_eq!(XML_ParseBuffer(p, 10_000, 0), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::InvalidArgument));
        std::ptr::copy_nonoverlapping(doc.as_ptr(), buffer.cast::<u8>(), doc.len());
        assert_eq!(XML_ParseBuffer(p, 3, 0), XML_STATUS_OK);
        assert_eq!(XML_ParseBuffer(p, 10_000, 0), XML_STATUS_ERROR);
        assert_eq!(XML_GetErrorCode(p), error(ErrorCode::InvalidArgument));
        assert_eq!(XML_ParseBuffer(p, 5, 0), XML_STATUS_OK);
        assert_eq!(XML_ParseBuffer(p, 0, 1), XML_STATUS_OK);
        assert_eq!(XML_GetErrorCode(p), XML_ERROR_NONE);
        XML_ParserFree(p);
    }
}

#[cfg(all(unix, not(miri)))]
#[test]
fn a_panic_inside_an_exported_function_aborts_instead_of_unwinding() {
    use std::os::unix::process::ExitStatusExt;
    const CHILD: &str = "EXPAT_CAPI_PANIC_CHILD";
    const SIGABRT: i32 = 6;
    if std::env::var_os(CHILD).is_some() {
        // SAFETY: NULL selects the default encoding.
        let p = unsafe { XML_ParserCreate(std::ptr::null()) };
        PANIC_ON_ENTRY.set(true);
        // SAFETY: `p` is live.
        let caught =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { XML_GetErrorCode(p) }));
        println!("unwound into the caller: {}", caught.is_err());
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "tests::a_panic_inside_an_exported_function_aborts_instead_of_unwinding",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("the test executable runs");
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert_eq!(
        child.status.signal(),
        Some(SIGABRT),
        "the panic must abort the process\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stderr.contains("injected panic inside an exported function"), "{stderr}");
    assert!(stderr.contains("panic in a function that cannot unwind"), "{stderr}");
    assert!(!stdout.contains("unwound into the caller"), "{stdout}");
}
