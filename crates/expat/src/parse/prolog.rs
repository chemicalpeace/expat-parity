//! The prolog: `prologInitProcessor`, `prologProcessor`, `doProlog` (the
//! roles of a prolog without a document type declaration),
//! `processXmlDecl`, and the implicit namespace context (`setContext` with
//! `implicitContext`).

use crate::fallible::{try_with_capacity, TryGrow};
use crate::heap::NoMemory;
use alloc::vec::Vec;

use super::accounting::Account;
use super::error::{Stop, XmlError};
use super::tracker::Pool;
use super::{Enc, Handler, ParamEntityParsing, Parser, Parsing, Processor};
use crate::role::Role;
use crate::tok::{
    Encoding, FoundEncoding, InitEncoding, Scan, State, Tok, init_scan_names, name_length,
    parse_xml_decl, prolog_tok,
};

/// The URI of the `xml` prefix (`implicitContext`, `xmlNamespace`).
pub(crate) const XML_NAMESPACE: &[u8] = b"http://www.w3.org/XML/1998/namespace";

/// Calls `$body` with `$e` bound to the encoding inside a [`Known`], so a
/// generic function is instantiated per encoding family.
macro_rules! with_known {
    ($k:expr, $e:ident => $body:expr) => {
        match $k {
            $crate::tok::Known::Normal(e) => {
                let $e = &e;
                $body
            }
            $crate::tok::Known::Utf16(e) => {
                let $e = &e;
                $body
            }
        }
    };
}
pub(crate) use with_known;

/// [`with_known`] with the encoding wrapped in [`crate::tok::Fifth`]
/// (names by XML 1.0 Fifth Edition).
macro_rules! with_known_fifth {
    ($k:expr, $e:ident => $body:expr) => {
        match $k {
            $crate::tok::Known::Normal(e) => {
                let $e = &$crate::tok::Fifth(e);
                $body
            }
            $crate::tok::Known::Utf16(e) => {
                let $e = &$crate::tok::Fifth(e);
                $body
            }
        }
    };
}
pub(crate) use with_known_fifth;

/// Calls `$body` with `$e` bound to the encoding inside an [`AnyEnc`]:
/// a built-in encoding through [`with_known`], or the application's.
macro_rules! with_enc {
    ($k:expr, $e:ident => $body:expr) => {
        match $k {
            $crate::parse::AnyEnc::Known(k) => $crate::parse::prolog::with_known!(k, $e => $body),
            $crate::parse::AnyEnc::Fifth(k) => $crate::parse::prolog::with_known_fifth!(k, $e => $body),
            $crate::parse::AnyEnc::Unknown(u) => {
                let $e = &u.enc;
                $body
            }
        }
    };
}
pub(crate) use with_enc;

/// How `doProlog` ended.
pub(crate) enum PrologDone {
    /// It returned (C: `return XML_ERROR_NONE` with `*nextPtr` set).
    Done,
    /// The XML declaration changed the encoding; C's loop continues with
    /// the next token, scanned in the new encoding, at this offset.
    Rescan(usize),
}

/// Converts `from` to UTF-8 completely (`poolStoreString` without the
/// terminating NUL). Stops early only where C does: at an incomplete
/// character, which the tokenizer never lets through.
pub(crate) fn to_utf8<E: Encoding>(enc: &E, from: &[u8]) -> Result<Vec<u8>, NoMemory> {
    let mut out = try_with_capacity(from.len())?;
    let mut chunk = [0u8; 64];
    let mut rest = from;
    loop {
        let r = enc.to_utf8(rest, &mut chunk);
        out.try_extend(chunk.get(..r.written).unwrap_or_default())?;
        rest = rest.get(r.read..).unwrap_or_default();
        if r.result != crate::tok::ConvertResult::OutputExhausted || (r.read == 0 && r.written == 0)
        {
            return Ok(out);
        }
    }
}

/// [`to_utf8`] appending to `out`, for the bytes of a token the scanner
/// accepted (a name, an attribute value without references). Such bytes are
/// whole characters, so where the input is already UTF-8 (`isUtf8`) the
/// conversion is a copy, as `utf8_toUtf8` makes it.
pub(crate) fn to_utf8_token_into<E: Encoding>(
    enc: &E,
    from: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), NoMemory> {
    if enc.is_utf8() {
        out.try_extend(from)?;
        #[cfg(debug_assertions)]
        {
            let start = out.len() - from.len();
            // The check needs memory of its own; without it there is
            // nothing to compare (D-061).
            if let Ok(copy) = to_utf8(enc, from) {
                debug_assert_eq!(out.get(start..), Some(copy.as_slice()));
            }
        }
        return Ok(());
    }
    let mut chunk = [0u8; 64];
    let mut rest = from;
    loop {
        let r = enc.to_utf8(rest, &mut chunk);
        out.try_extend(chunk.get(..r.written).unwrap_or_default())?;
        rest = rest.get(r.read..).unwrap_or_default();
        if r.result != crate::tok::ConvertResult::OutputExhausted || (r.read == 0 && r.written == 0)
        {
            return Ok(());
        }
    }
}

impl Parser {
    /// `initializeEncoding`: the initial encoding for the name the
    /// application gave. An unknown name goes to `handleUnknownEncoding`.
    pub(crate) fn initialize_encoding<H: Handler>(&mut self, h: &mut H) -> Result<(), Stop> {
        match InitEncoding::new(self.protocol_encoding_name.as_deref(), self.ns) {
            Some(init) => {
                self.enc = Enc::Init(init);
                Ok(())
            }
            None => {
                let name = crate::fallible::try_copy_opt(&self.protocol_encoding_name)?.unwrap_or_default();
                self.handle_unknown_encoding(h, &name)
            }
        }
    }

    /// `prologInitProcessor`.
    pub(crate) fn prolog_init_processor<H: Handler>(
        &mut self,
        h: &mut H,
        buf: &[u8],
        s: usize,
        next_ptr: &mut usize,
    ) -> Result<(), Stop> {
        self.initialize_encoding(h)?;
        self.processor = Processor::Prolog;
        self.prolog_processor(h, buf, s, next_ptr)
    }

    /// `prologProcessor`: scans one token (detecting the encoding first if
    /// necessary) and hands it to `doProlog`.
    pub(crate) fn prolog_processor<H: Handler>(
        &mut self,
        h: &mut H,
        buf: &[u8],
        s: usize,
        next_ptr: &mut usize,
    ) -> Result<(), Stop> {
        let mut s = s;
        loop {
            let (k, scanned) = match self.enc {
                Enc::Init(init) => {
                    let r = init_scan_names(&init, self.fifth_edition_names, State::Prolog, buf, s);
                    match r.encoding {
                        Some(k) => {
                            self.enc = Enc::Known(k);
                            (self.known_enc(k), r.scanned)
                        }
                        None => return self.prolog_undecided(r.scanned.scan, s, next_ptr),
                    }
                }
                Enc::Known(_) | Enc::Unknown => {
                    let Some(k) = self.decided_enc() else {
                        return Err(XmlError::UnexpectedState.into());
                    };
                    let scanned = k.tok(State::Prolog, buf, s);
                    (k, scanned)
                }
            };
            let next = scanned.next.unwrap_or(s);
            let have_more = !self.final_buffer;
            let done = with_enc!(k, e => self.do_prolog(h, e, buf, s, scanned.scan, next, next_ptr, have_more, true, Account::Direct))?;
            match done {
                PrologDone::Done => return Ok(()),
                PrologDone::Rescan(at) => s = at,
            }
        }
    }

    /// `doProlog` for the first scan while the encoding is still
    /// undecided: `initScan` then returns only `XML_TOK_NONE` or
    /// `XML_TOK_PARTIAL`, which `doProlog` handles before it uses the
    /// encoding.
    fn prolog_undecided(&mut self, tok: Scan, s: usize, next_ptr: &mut usize) -> Result<(), Stop> {
        self.event_ptr = Some(s);
        self.event_end_ptr = Some(s);
        if !self.final_buffer && tok != Scan::Invalid {
            *next_ptr = s;
            return Ok(());
        }
        Err(match tok {
            Scan::Invalid => XmlError::InvalidToken,
            Scan::PartialChar => XmlError::PartialChar,
            Scan::None => XmlError::NoElements,
            _ => XmlError::UnclosedToken,
        }
        .into())
    }

    /// `doProlog`: handles `tok` (`buf[s..next]`) and the following tokens,
    /// of the document entity (`XML_ACCOUNT_DIRECT`) or of the replacement
    /// text of an internal parameter entity (`XML_ACCOUNT_ENTITY_EXPANSION`,
    /// internal encoding, `allow_closing_doctype == false`).
    #[allow(clippy::too_many_arguments)] // reason: mirrors the C signature of doProlog.
    pub(crate) fn do_prolog<E: Encoding, H: Handler>(
        &mut self,
        h: &mut H,
        enc: &E,
        buf: &[u8],
        s: usize,
        tok: Scan,
        next: usize,
        next_ptr: &mut usize,
        have_more: bool,
        allow_closing_doctype: bool,
        account: Account,
    ) -> Result<PrologDone, Stop> {
        let end = buf.len();
        let (mut s, mut tok, mut next) = (s, tok, next);
        loop {
            self.ev(enc, Some(s));
            self.ev_end(enc, Some(next));
            let t = match tok {
                Scan::Token(t) => t,
                _ => {
                    if have_more && tok != Scan::Invalid {
                        *next_ptr = s;
                        return Ok(PrologDone::Done);
                    }
                    match tok {
                        Scan::Invalid => {
                            self.ev(enc, Some(next));
                            return Err(XmlError::InvalidToken.into());
                        }
                        Scan::Partial => return Err(XmlError::UnclosedToken.into()),
                        Scan::PartialChar => return Err(XmlError::PartialChar.into()),
                        Scan::PartialToken(Tok::PrologS) => Tok::PrologS,
                        Scan::None => {
                            // For an internal PE NOT referenced between
                            // declarations.
                            if enc.is_internal()
                                && !self
                                    .open_internal_entities
                                    .last()
                                    .is_some_and(|o| o.between_decl)
                            {
                                *next_ptr = s;
                                return Ok(PrologDone::Done);
                            }
                            // WFC: PE Between Declarations - must check
                            // that PE contains complete markup, not only
                            // for external PEs, but also for internal PEs
                            // if the reference occurs between
                            // declarations.
                            if self.is_param_entity || enc.is_internal() {
                                if self.prolog_state.token_role(Scan::None, enc, buf, end, end)
                                    == Role::Error
                                {
                                    return Err(XmlError::IncompletePe.into());
                                }
                                *next_ptr = s;
                                return Ok(PrologDone::Done);
                            }
                            return Err(XmlError::NoElements.into());
                        }
                        Scan::PartialToken(t) => {
                            next = end;
                            t
                        }
                        // C negates any other negative value; the prolog
                        // scanner returns neither of these, and negating
                        // gives XML_TOK_EMPTY_ELEMENT_WITH_ATTS (3) and
                        // XML_TOK_END_TAG (5).
                        Scan::TrailingCr => {
                            next = end;
                            Tok::EmptyElementWithAtts
                        }
                        Scan::TrailingRsqb => {
                            next = end;
                            Tok::EndTag
                        }
                        Scan::Token(t) => t,
                    }
                }
            };
            let role = self
                .prolog_state
                .token_role(Scan::Token(t), enc, buf, s, next);
            if !matches!(role, Role::InstanceStart | Role::XmlDecl | Role::TextDecl)
                && !self.diff_tolerated(Scan::Token(t), buf, s, next, account)
            {
                return Err(XmlError::AmplificationLimitBreach.into());
            }
            let mut rescan = false;
            // `handleDefault`: whether the token goes to the default
            // handler after the role is processed.
            let handle_default;
            match role {
                Role::XmlDecl => {
                    rescan = self.process_xml_decl(h, enc, buf, s, next, false)?;
                    handle_default = false;
                }
                // A text declaration of an external parameter entity or
                // the external subset.
                Role::TextDecl => {
                    rescan = self.process_xml_decl(h, enc, buf, s, next, true)?;
                    handle_default = false;
                }
                Role::IgnoreSect => {
                    self.report_default(h, enc, buf, s, next);
                    handle_default = false;
                    let mut start = Some(next);
                    self.do_ignore_section(h, enc, buf, &mut start, next_ptr, have_more)?;
                    match start {
                        Some(n) => next = n,
                        None => {
                            self.processor = Processor::IgnoreSection;
                            return Ok(PrologDone::Done);
                        }
                    }
                }
                Role::InstanceStart => {
                    // Without a document type declaration this is the last
                    // chance to read the foreign DTD (`xmlparse.c`
                    // 5755-5797).
                    if self.use_foreign_dtd {
                        let had_param_entity_refs = self.dtd.has_param_entity_refs;
                        self.dtd.has_param_entity_refs = true;
                        if self.param_entity_parsing != ParamEntityParsing::Never && self.handlers.external_entity_ref {
                            self.read_external_subset(h)?;
                            if !self.dtd.param_entity_read {
                                self.dtd.has_param_entity_refs = had_param_entity_refs;
                            }
                        }
                    }
                    self.processor = Processor::Content;
                    self.content_processor(h, buf, s, next_ptr)?;
                    return Ok(PrologDone::Done);
                }
                Role::Pi => {
                    self.report_processing_instruction(h, enc, buf, s, next)?;
                    handle_default = false;
                }
                Role::Comment => {
                    self.report_comment(h, enc, buf, s, next)?;
                    handle_default = false;
                }
                Role::None => handle_default = t != Tok::Bom,
                Role::DoctypeNone => handle_default = !self.handlers.start_doctype_decl,
                Role::Error => {
                    return Err(match t {
                        // PE references in internal subset are not allowed
                        // within declarations.
                        Tok::ParamEntityRef => XmlError::ParamEntityRef,
                        Tok::XmlDecl => XmlError::MisplacedXmlPi,
                        _ => XmlError::Syntax,
                    }
                    .into());
                }
                // Every other role belongs to a document type declaration.
                _ => {
                    handle_default = self.dtd_role(h, enc, buf, role, t, s, next, allow_closing_doctype)?;
                }
            }
            if handle_default {
                self.report_default(h, enc, buf, s, next);
            }
            match self.control.get() {
                Parsing::Suspended => {
                    *next_ptr = next;
                    return Ok(PrologDone::Done);
                }
                Parsing::Finished => return Err(XmlError::Aborted.into()),
                Parsing::Parsing if self.reenter => {
                    *next_ptr = next;
                    return Ok(PrologDone::Done);
                }
                Parsing::Parsing | Parsing::Initialized => {}
            }
            if rescan {
                return Ok(PrologDone::Rescan(next));
            }
            s = next;
            let r = prolog_tok(enc, buf, s);
            tok = r.scan;
            if let Some(n) = r.next {
                next = n;
            }
        }
    }

    /// `processXmlDecl(parser, isGeneralTextEntity, s, next)`: the XML
    /// declaration of the document entity (`general_text == false`, also
    /// used by C for the text declaration of an external parameter entity
    /// read inside an entity value) or a text declaration. Returns whether
    /// the declaration switched the parser to another encoding.
    pub(crate) fn process_xml_decl<E: Encoding, H: Handler>(
        &mut self,
        h: &mut H,
        enc: &E,
        buf: &[u8],
        s: usize,
        next: usize,
        general_text: bool,
    ) -> Result<bool, Stop> {
        if !self.diff_tolerated(Scan::Token(Tok::XmlDecl), buf, s, next, Account::Direct)
        {
            return Err(XmlError::AmplificationLimitBreach.into());
        }
        let d = parse_xml_decl(general_text, enc, self.ns, buf, s, next);
        if !d.ok {
            if d.bad.is_some() {
                self.event_ptr = d.bad;
            }
            return Err(if general_text { XmlError::TextDecl } else { XmlError::XmlDecl }.into());
        }
        let standalone = match d.standalone {
            None => -1,
            Some(false) => 0,
            Some(true) => 1,
        };
        if !general_text && standalone == 1 {
            self.dtd.standalone = true;
            if self.param_entity_parsing == ParamEntityParsing::UnlessStandalone {
                self.param_entity_parsing = ParamEntityParsing::Never;
            }
        }
        if self.handlers.xml_decl {
            let enc_name = d
                .encoding_name
                .map(|p| {
                    let n = name_length(enc, buf, p);
                    to_utf8(enc, buf.get(p..p + n).unwrap_or_default())
                })
                .transpose()?;
            let version = match (d.version, d.version_end) {
                (Some(v), Some(ve)) => Some(to_utf8(
                    enc,
                    buf.get(v..ve.saturating_sub(E::MINBPC)).unwrap_or_default(),
                )?),
                _ => None,
            };
            // Both strings are stored in `m_temp2Pool` (cleared at the end
            // of `processXmlDecl`).
            let direct = self.direct();
            let no_mem = |_| Stop::Error(XmlError::NoMemory);
            if let Some(n) = &enc_name {
                self.tracker.store_text(Pool::Temp2, n, direct).map_err(no_mem)?;
            }
            if let Some(v) = &version {
                self.tracker.store_text(Pool::Temp2, v, direct).map_err(no_mem)?;
            }
            self.locate(h);
            h.xml_decl(version.as_deref(), enc_name.as_deref(), standalone);
        } else {
            self.report_default(h, enc, buf, s, next);
        }
        let stored = self.handlers.xml_decl && (d.encoding_name.is_some() || d.version.is_some());
        let r = self.process_xml_decl_encoding(h, enc, buf, &d, stored);
        self.tracker.temp2_pool.clear();
        r
    }

    /// The encoding part of `processXmlDecl`; `stored`: the handler's
    /// strings are in `m_temp2Pool`.
    fn process_xml_decl_encoding<E: Encoding, H: Handler>(
        &mut self,
        h: &mut H,
        enc: &E,
        buf: &[u8],
        d: &crate::tok::XmlDecl,
        stored: bool,
    ) -> Result<bool, Stop> {
        if self.protocol_encoding_name.is_some() {
            return Ok(false);
        }
        let Enc::Known(cur) = self.enc else {
            return Ok(false);
        };
        match d.encoding {
            Some(FoundEncoding::Known(new)) => {
                let m = new.min_bytes_per_char();
                if m != cur.min_bytes_per_char() || (m == 2 && new != cur) {
                    self.event_ptr = d.encoding_name;
                    return Err(XmlError::IncorrectEncoding.into());
                }
                self.enc = Enc::Known(new);
                Ok(new != cur)
            }
            // `findEncoding` returned the parser's own encoding.
            Some(FoundEncoding::Input) => Ok(false),
            Some(FoundEncoding::Unrecognized) | None => {
                if let Some(p) = d.encoding_name {
                    let n = name_length(enc, buf, p);
                    let name = to_utf8(enc, buf.get(p..p + n).unwrap_or_default())?;
                    if !(stored && self.handlers.xml_decl) {
                        // `poolStoreString(&parser->m_temp2Pool, ...)` of
                        // the name for `handleUnknownEncoding`.
                        let direct = self.direct();
                        self.tracker
                            .store_text(Pool::Temp2, &name, direct)
                            .map_err(|_| Stop::Error(XmlError::NoMemory))?;
                    }
                    return match self.handle_unknown_encoding(h, &name) {
                        Ok(()) => Ok(true),
                        Err(Stop::Error(XmlError::UnknownEncoding)) => {
                            self.event_ptr = d.encoding_name;
                            Err(XmlError::UnknownEncoding.into())
                        }
                        Err(e) => Err(e),
                    };
                }
                Ok(false)
            }
        }
    }

    /// `setContext(parser, implicitContext)`: binds the `xml` prefix,
    /// through the same `m_tempPool` and `dtd->pool` steps as any context
    /// (D-034 stage 4: C's first `m_tempPool` block comes from here).
    pub(crate) fn set_implicit_context(&mut self) -> bool {
        let mut context = alloc::vec::Vec::new();
        if context.try_extend(b"xml=").is_err() || context.try_extend(XML_NAMESPACE).is_err() {
            return false;
        }
        self.set_context(&context)
    }
}
