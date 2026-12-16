//! The parser core of `xmlparse.c`: parser state, the input buffer, and the
//! processors that turn tokens into events.
//!
//! [`Parser`] holds the state of `struct XML_ParserStruct` that the ported
//! processors use. Input arrives through [`Parser::parse`] (`XML_Parse`) or
//! [`Parser::get_buffer`] + [`Parser::parse_buffer`] (`XML_GetBuffer` /
//! `XML_ParseBuffer`); the buffer is managed exactly like C's (initial size,
//! doubling, the 1024 bytes of context kept before the parse position,
//! `XML_CONTEXT_BYTES`), because the reparse-deferral heuristic of
//! `callProcessor` depends on its free space and therefore decides when a
//! partial token is scanned again.
//!
//! Events go to a [`Handler`]. C decides some behaviour by whether a
//! handler is set (for example where the event pointer points after an
//! empty element), so which handlers are "set" is part of the parser
//! configuration ([`HandlerSet`]) rather than of the handler object.
//!
//! Scope (`docs/STATE.md`): the prolog, the document type declaration with
//! entities and the amplification limits (module 11), external entity
//! parsers driven by the external entity reference handler (module 11d),
//! content, attributes, namespaces, CDATA sections and the epilog. The
//! application-facing API (`XML_StopParser`, the default handler,
//! unknown-encoding handlers) is module 12.
//!
//! ```
//! # #[cfg(feature = "internal-api")] {
//! use expat::internal::parse::{Handler, HandlerSet, Parser, Status};
//!
//! #[derive(Default)]
//! struct Names(Vec<Vec<u8>>);
//! impl Handler for Names {
//!     fn start_element(&mut self, name: &[u8], _atts: &[(&[u8], &[u8])], _specified: i32) {
//!         self.0.push(name.to_vec());
//!     }
//! }
//!
//! let mut p = Parser::new(None, None, [0; 16]);
//! p.set_handlers(HandlerSet { start_element: true, ..HandlerSet::default() });
//! let mut names = Names::default();
//! assert_eq!(p.parse(&mut names, b"<doc><a x='1'/></doc>", true), Status::Ok);
//! assert_eq!(names.0, [b"doc".to_vec(), b"a".to_vec()]);
//! # }
//! ```

// Offsets into the parse buffer are bounded by its length, which is at
// most `i32::MAX` like C's `int` buffer sizes; counters that C lets wrap
// use explicit wrapping operations.
// reason: all arithmetic in this module tree is bounded as stated above.
#![allow(clippy::arithmetic_side_effects)]

mod accounting;
pub mod c_layout;
mod content;
mod control;
mod debug;
mod decl;
mod dtd;
mod entity;
mod error;
mod expansion;
mod external;
mod model;
mod prolog;
mod tracker;
mod unknown;

#[cfg(test)]
mod tests;

pub use accounting::{Account, Accounting};
pub use debug::DebugOutput;
pub use tracker::{AllocTracker, MemorySuite, PoolShadow, TableShadow, Tracker, TrackerEvent, TrackerHeap, CREATION_CHARGE, TRACKER_SIZES};
pub use dtd::{
    AttributeId, Binding, BindingId, DefaultAttribute, Dtd, ElementType, Entity, EntityRef, Prefix,
    PrefixId,
};
pub use model::{ContentModel, ContentNode, ContentQuant, ContentType, Scaffold};
pub use control::{Control, Pending};
pub use error::{Stop, XmlError};
pub use external::{ExternalEntities, ExternalEntityParser};
pub use unknown::{ConvertFn, EncodingInfo, ReleaseFn};

use crate::fallible::{try_arc, try_copy, try_filled, try_with_capacity, TryGrow};
use crate::heap::NoMemory;
use alloc::sync::Arc;
use alloc::vec::Vec;

use crate::siphash::SipKey;
use crate::tok::{
    Attribute, ConvertResult, Encoding, InitEncoding, Known, Position, update_position,
};

/// `INIT_BUFFER_SIZE`: the size of the first buffer (twice this before
/// libexpat 2.11.0, whose size loop doubled before comparing).
const INIT_BUFFER_SIZE: usize = 1024;
/// `XML_CONTEXT_BYTES`: bytes kept before the parse position (D-002).
const XML_CONTEXT_BYTES: usize = 1024;
/// `INIT_DATA_BUF_SIZE`: the buffer character data is converted into.
pub(crate) const INIT_DATA_BUF_SIZE: usize = 1024;
/// `INIT_ATTS_SIZE`
pub(crate) const INIT_ATTS_SIZE: usize = 16;

/// `enum XML_Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// `XML_STATUS_ERROR`
    Error,
    /// `XML_STATUS_OK`
    Ok,
    /// `XML_STATUS_SUSPENDED`
    Suspended,
}

/// `enum XML_Parsing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Parsing {
    /// `XML_INITIALIZED`
    Initialized,
    /// `XML_PARSING`
    Parsing,
    /// `XML_FINISHED`
    Finished,
    /// `XML_SUSPENDED`
    Suspended,
}

/// `enum XML_ParamEntityParsing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamEntityParsing {
    /// `XML_PARAM_ENTITY_PARSING_NEVER`
    Never,
    /// `XML_PARAM_ENTITY_PARSING_UNLESS_STANDALONE`
    UnlessStandalone,
    /// `XML_PARAM_ENTITY_PARSING_ALWAYS`
    Always,
}

/// Which handlers are set (C: which handler pointers are non-`NULL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct HandlerSet {
    /// `XML_SetXmlDeclHandler`
    pub xml_decl: bool,
    /// `XML_SetStartElementHandler`
    pub start_element: bool,
    /// `XML_SetEndElementHandler`
    pub end_element: bool,
    /// `XML_SetCharacterDataHandler`
    pub character_data: bool,
    /// `XML_SetProcessingInstructionHandler`
    pub processing_instruction: bool,
    /// `XML_SetCommentHandler`
    pub comment: bool,
    /// `XML_SetStartCdataSectionHandler`
    pub start_cdata_section: bool,
    /// `XML_SetEndCdataSectionHandler`
    pub end_cdata_section: bool,
    /// `XML_SetStartNamespaceDeclHandler`
    pub start_namespace_decl: bool,
    /// `XML_SetEndNamespaceDeclHandler`
    pub end_namespace_decl: bool,
    /// `XML_SetSkippedEntityHandler`
    pub skipped_entity: bool,
    /// `XML_SetStartDoctypeDeclHandler`
    pub start_doctype_decl: bool,
    /// `XML_SetEndDoctypeDeclHandler`
    pub end_doctype_decl: bool,
    /// `XML_SetEntityDeclHandler`
    pub entity_decl: bool,
    /// `XML_SetUnparsedEntityDeclHandler`
    pub unparsed_entity_decl: bool,
    /// `XML_SetNotationDeclHandler`
    pub notation_decl: bool,
    /// `XML_SetElementDeclHandler`
    pub element_decl: bool,
    /// `XML_SetAttlistDeclHandler`
    pub attlist_decl: bool,
    /// `XML_SetExternalEntityRefHandler` (module 11d). The library never
    /// reads an external entity itself; the handler decides.
    pub external_entity_ref: bool,
    /// `XML_SetNotStandaloneHandler` (module 11d).
    pub not_standalone: bool,
    /// Report each event's position first ([`Handler::event_position`]),
    /// for a caller that asks for positions from inside its handlers.
    pub event_position: bool,
    /// `XML_SetDefaultHandler` / `XML_SetDefaultHandlerExpand`: the text
    /// of the document that no other set handler reports, as written
    /// (converted to UTF-8).
    pub default: bool,
    /// `!m_defaultExpandInternalEntities`: set by `XML_SetDefaultHandler`
    /// (even with a `NULL` handler), cleared by
    /// `XML_SetDefaultHandlerExpand`. A reference to an internal general
    /// entity in content is then not expanded; it goes to the skipped
    /// entity handler, or else the default handler.
    pub no_default_expand: bool,
    /// Report each event's text first ([`Handler::event_text`]), for a
    /// caller that passes the current event to the default handler from
    /// inside its handlers (`XML_DefaultCurrent`).
    pub event_text: bool,
    /// Report each event's place in the input buffer first
    /// ([`Handler::event_input`]), for a caller that asks for
    /// `XML_GetInputContext` or `XML_GetCurrentByteCount` from inside its
    /// handlers.
    pub event_input: bool,
    /// Report `XML_GetIdAttributeIndex` before each start element event
    /// ([`Handler::id_attribute_index`]).
    pub id_attribute: bool,
}

/// Receives the parser's events. Only the methods whose [`HandlerSet`]
/// flag is set are called. Strings are UTF-8 (`XML_Char`, D-002); a C
/// `NULL` string is `None`.
pub trait Handler {
    /// The position of the event reported next, when
    /// [`HandlerSet::event_position`] is set: what
    /// `XML_GetCurrentLineNumber64`, `XML_GetCurrentColumnNumber64` and
    /// `XML_GetCurrentByteIndex64` return inside its handler.
    fn event_position(&mut self, _line: u64, _column: u64, _byte_index: i64) {}
    /// The text of the event reported next, when [`HandlerSet::event_text`]
    /// is set: what `XML_DefaultCurrent` passes to the default handler, in
    /// the pieces `reportDefault` would pass.
    fn event_text(&mut self, _pieces: &[&[u8]]) {}
    /// The input buffer of the event reported next, when
    /// [`HandlerSet::event_input`] is set: what `XML_GetInputContext64`
    /// returns inside its handler (`None` for `NULL`: `buffer` is then
    /// empty) and what `XML_GetCurrentByteCount64` returns.
    fn event_input(&mut self, _buffer: &[u8], _offset: Option<usize>, _byte_count: u64) {}
    /// `XML_GetIdAttributeIndex` for the start element event reported
    /// next, when [`HandlerSet::id_attribute`] is set.
    fn id_attribute_index(&mut self, _index: i32) {}
    /// A base set by `XML_SetBase` from inside a handler, asked for before
    /// the base is next used: `Some(base)` replaces the base, `None` keeps
    /// it.
    fn take_base(&mut self) -> Option<Option<Vec<u8>>> {
        None
    }
    /// `XML_UnknownEncodingHandler`: the encoding `name` (UTF-8), which no
    /// built-in encoding has. `None` refuses it
    /// (`XML_ERROR_UNKNOWN_ENCODING`).
    fn unknown_encoding(&mut self, _name: &[u8]) -> Option<EncodingInfo> {
        None
    }
    /// `XML_XmlDeclHandler`: `standalone` is -1 (absent), 0 or 1.
    fn xml_decl(&mut self, _version: Option<&[u8]>, _encoding: Option<&[u8]>, _standalone: i32) {}
    /// `XML_StartElementHandler`: the attributes as (name, value) pairs in
    /// libexpat's order, and `XML_GetSpecifiedAttributeCount` (twice the
    /// number of attributes given in the tag).
    fn start_element(&mut self, _name: &[u8], _atts: &[(&[u8], &[u8])], _specified: i32) {}
    /// `XML_EndElementHandler`.
    fn end_element(&mut self, _name: &[u8]) {}
    /// `XML_CharacterDataHandler`.
    fn character_data(&mut self, _data: &[u8]) {}
    /// `XML_ProcessingInstructionHandler`.
    fn processing_instruction(&mut self, _target: &[u8], _data: &[u8]) {}
    /// `XML_CommentHandler`.
    fn comment(&mut self, _data: &[u8]) {}
    /// `XML_StartCdataSectionHandler`.
    fn start_cdata_section(&mut self) {}
    /// `XML_EndCdataSectionHandler`.
    fn end_cdata_section(&mut self) {}
    /// `XML_StartNamespaceDeclHandler`.
    fn start_namespace_decl(&mut self, _prefix: Option<&[u8]>, _uri: Option<&[u8]>) {}
    /// `XML_EndNamespaceDeclHandler`.
    fn end_namespace_decl(&mut self, _prefix: Option<&[u8]>) {}
    /// `XML_DefaultHandler`: a piece of the document's text, as written.
    fn default_data(&mut self, _data: &[u8]) {}
    /// `XML_SkippedEntityHandler`.
    fn skipped_entity(&mut self, _name: &[u8], _is_param: bool) {}
    /// `XML_ExternalEntityRefHandler`: `context` is `None` for parameter
    /// entities and the external subset, otherwise C's `getContext`
    /// string. `parsers` creates the external entity parser
    /// (`XML_ExternalEntityParserCreate`) that reads the entity's bytes,
    /// which the handler supplies: the library never fetches anything.
    /// Returns `false` for `XML_STATUS_ERROR`, which stops the parse with
    /// `XML_ERROR_EXTERNAL_ENTITY_HANDLING`. The default refuses.
    fn external_entity_ref(
        &mut self,
        _parsers: &mut ExternalEntities<'_>,
        _context: Option<&[u8]>,
        _base: Option<&[u8]>,
        _system_id: Option<&[u8]>,
        _public_id: Option<&[u8]>,
    ) -> bool {
        false
    }
    /// `XML_NotStandaloneHandler`: `false` stops the parse with
    /// `XML_ERROR_NOT_STANDALONE`. The default refuses.
    fn not_standalone(&mut self) -> bool {
        false
    }
    /// `XML_StartDoctypeDeclHandler`.
    fn start_doctype_decl(
        &mut self,
        _name: &[u8],
        _sysid: Option<&[u8]>,
        _pubid: Option<&[u8]>,
        _has_internal_subset: bool,
    ) {
    }
    /// `XML_EndDoctypeDeclHandler`.
    fn end_doctype_decl(&mut self) {}
    /// `XML_EntityDeclHandler`: `value` is the replacement text of an
    /// internal entity (`None` for an external one).
    #[allow(clippy::too_many_arguments)] // reason: mirrors XML_EntityDeclHandler.
    fn entity_decl(
        &mut self,
        _name: &[u8],
        _is_param: bool,
        _value: Option<&[u8]>,
        _base: Option<&[u8]>,
        _sysid: Option<&[u8]>,
        _pubid: Option<&[u8]>,
        _notation: Option<&[u8]>,
    ) {
    }
    /// `XML_UnparsedEntityDeclHandler`.
    fn unparsed_entity_decl(
        &mut self,
        _name: &[u8],
        _base: Option<&[u8]>,
        _sysid: Option<&[u8]>,
        _pubid: Option<&[u8]>,
        _notation: &[u8],
    ) {
    }
    /// `XML_NotationDeclHandler`.
    fn notation_decl(
        &mut self,
        _name: &[u8],
        _base: Option<&[u8]>,
        _sysid: Option<&[u8]>,
        _pubid: Option<&[u8]>,
    ) {
    }
    /// `XML_ElementDeclHandler`.
    fn element_decl(&mut self, _name: &[u8], _model: &ContentModel) {}
    /// `XML_AttlistDeclHandler`: `dflt` is `None` for `#IMPLIED` and
    /// `#REQUIRED`; `is_required` is true for `#REQUIRED` and `#FIXED`.
    fn attlist_decl(
        &mut self,
        _elname: &[u8],
        _attname: &[u8],
        _att_type: &[u8],
        _dflt: Option<&[u8]>,
        _is_required: bool,
    ) {
    }
}

/// White-box view of the input buffer (offsets from `m_buffer`, -1 for a
/// `NULL` pointer), for the differential tests of buffer management.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BufferState {
    /// `m_bufferPtr`
    pub buffer_ptr: i64,
    /// `m_bufferEnd`
    pub buffer_end: i64,
    /// `m_bufferLim`
    pub buffer_lim: i64,
    /// `m_partialTokenBytesBefore`
    pub partial_token_bytes_before: usize,
    /// `m_lastBufferRequestSize`
    pub last_buffer_request_size: usize,
    /// `m_parseEndByteIndex`
    pub parse_end_byte_index: u64,
    /// `m_eventPtr`
    pub event_ptr: i64,
    /// `m_positionPtr`
    pub position_ptr: i64,
}

/// The parser's encoding (`m_encoding`): the initial encoding until
/// detection has seen enough bytes, then a built-in encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Enc {
    /// `&m_initEncoding.initEnc`
    Init(InitEncoding),
    /// A built-in encoding.
    Known(Known),
    /// The encoding an unknown-encoding handler described, kept in
    /// [`Parser::unknown`] (`m_unknownEncodingMem`).
    Unknown,
}

/// A decided encoding, held apart from the parser so that the scanning
/// functions can borrow the parser mutably.
#[derive(Debug, Clone)]
pub(crate) enum AnyEnc {
    Known(Known),
    /// A built-in encoding with names by XML 1.0 Fifth Edition
    /// ([`Parser::set_fifth_edition_names`]).
    Fifth(Known),
    Unknown(Arc<unknown::UnknownEnc>),
}

impl AnyEnc {
    /// `XmlTok` in `state` (the built-in encodings' or the application's).
    pub(crate) fn tok(&self, state: crate::tok::State, buf: &[u8], s: usize) -> crate::tok::Scanned {
        match self {
            AnyEnc::Known(k) => k.tok(state, buf, s),
            AnyEnc::Fifth(k) => k.tok_names(true, state, buf, s),
            AnyEnc::Unknown(u) => crate::tok::tok(&u.enc, state, buf, s),
        }
    }
}

/// `m_processor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Processor {
    PrologInit,
    Prolog,
    /// `externalEntityInitProcessor`
    ExternalEntityInit,
    /// `externalEntityInitProcessor2`
    ExternalEntityInit2,
    /// `externalEntityInitProcessor3`
    ExternalEntityInit3,
    /// `externalParEntInitProcessor`
    ExternalParEntInit,
    /// `externalParEntProcessor`
    ExternalParEnt,
    /// `entityValueInitProcessor`
    EntityValueInit,
    /// `entityValueProcessor`
    EntityValue,
    /// `ignoreSectionProcessor`
    IgnoreSection,
    Content,
    /// `externalEntityContentProcessor`: content of an external entity,
    /// counted as `XML_ACCOUNT_ENTITY_EXPANSION`.
    ExternalEntityContent,
    CdataSection,
    Epilog,
    /// `internalEntityProcessor`
    InternalEntity,
    Error,
}

/// One attribute of [`AppAtts`]: where its name and value are in
/// [`AppAtts::text`], and its attribute id.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AppAtt {
    /// `text[name.0..name.1]`
    pub name: (usize, usize),
    /// `text[value.0..value.1]`
    pub value: (usize, usize),
    /// The attribute id in `dtd.attribute_ids`.
    pub id: crate::hash::EntryId,
}

/// The attribute list `storeAtts` builds for the start handler, in buffers
/// kept across start tags (C: `m_atts` and `m_tempPool`).
#[derive(Debug, Clone, Default)]
pub(crate) struct AppAtts {
    /// Names and values, back to back.
    pub text: Vec<u8>,
    /// The attributes in handler order.
    pub list: Vec<AppAtt>,
    /// Scratch for one normalised attribute value.
    pub value: Vec<u8>,
}

/// An open element (`TAG`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Tag {
    /// `rawName[0..rawNameLength]`: the name as it appears in the input.
    pub raw_name: Vec<u8>,
    /// The name as the handlers see it (converted, and expanded with its
    /// namespace URI when namespace processing is on).
    pub name: Vec<u8>,
    /// `bindings`: namespace bindings made by this element.
    pub bindings: Option<BindingId>,
}

/// The parser state (`struct XML_ParserStruct`, the fields modules 9-10
/// use).
#[derive(Debug, Clone)]
pub struct Parser {
    // Input buffer (offsets into `buffer`; C pointers).
    /// `m_buffer[0..bufferLim]`; empty while `m_buffer` is `NULL`. Shared
    /// so that the processors read it through their own handle while the
    /// event position ([`Parser::event_position`]) reads it through the
    /// parser; it is only written between parses, when the parser holds the
    /// only handle.
    pub(crate) buffer: Arc<Vec<u8>>,
    /// `m_buffer != NULL`
    pub(crate) has_buffer: bool,
    /// `m_bufferPtr`
    pub(crate) buffer_ptr: usize,
    /// `m_bufferEnd`
    pub(crate) buffer_end: usize,
    /// `m_parseEndByteIndex`
    pub(crate) parse_end_byte_index: u64,
    /// `m_parseEndPtr` (`None` = `NULL`)
    pub(crate) parse_end_ptr: Option<usize>,
    /// `m_partialTokenBytesBefore`
    pub(crate) partial_token_bytes_before: usize,
    /// Bytes handed to the processors so far (what libexpat's test build
    /// adds to `g_bytesScanned` in `callProcessor`).
    pub(crate) bytes_scanned: u64,
    /// `m_reparseDeferralEnabled`
    pub(crate) reparse_deferral_enabled: bool,
    /// Names by XML 1.0 Fifth Edition instead of libexpat's Fourth Edition
    /// classes ([`Parser::set_fifth_edition_names`]); off by default.
    pub(crate) fifth_edition_names: bool,
    /// `m_lastBufferRequestSize` (a `size_t` since libexpat 2.11.0)
    pub(crate) last_buffer_request_size: usize,
    /// `m_eventPtr`
    pub(crate) event_ptr: Option<usize>,
    /// `m_eventEndPtr`
    pub(crate) event_end_ptr: Option<usize>,
    /// `m_positionPtr`
    pub(crate) position_ptr: Option<usize>,
    /// `m_position`
    pub(crate) position: Position,
    /// The position of an earlier event of the current parse call and the
    /// offset it was taken at: where [`Parser::event_position`] resumes
    /// counting. Kept apart from `position` so that reporting event
    /// positions leaves the C state as it is.
    pub(crate) located: Option<(usize, Position)>,

    // Configuration.
    /// Which handlers are set.
    pub(crate) handlers: HandlerSet,
    /// `m_protocolEncodingName`
    pub(crate) protocol_encoding_name: Option<Vec<u8>>,
    /// The encoding of an unknown-encoding handler, when [`Enc::Unknown`].
    pub(crate) unknown: Option<Arc<unknown::UnknownEnc>>,
    /// `m_unknownEncodingMem != NULL`: charged to the tracker until the
    /// parser is reset or freed.
    pub(crate) unknown_encoding_mem: bool,
    /// `m_ns`
    pub(crate) ns: bool,
    /// `m_ns_triplets`
    pub(crate) ns_triplets: bool,
    /// `m_namespaceSeparator`
    pub(crate) namespace_separator: u8,
    /// `m_paramEntityParsing`
    pub(crate) param_entity_parsing: ParamEntityParsing,
    /// `m_hash_secret_salt_128`
    pub(crate) salt: SipKey,

    // Parse state.
    /// `m_encoding`
    pub(crate) enc: Enc,
    /// `m_prologState`
    pub(crate) prolog_state: crate::role::PrologState,
    /// `m_processor`
    pub(crate) processor: Processor,
    /// `m_errorCode`
    pub(crate) error_code: Stop,
    /// `m_parsingStatus.parsing`, shared with the stop handles.
    pub(crate) control: Arc<Control>,
    /// The document event whose text [`Handler::event_text`] reported
    /// last (`m_eventPtr`, `m_eventEndPtr`), for
    /// [`Parser::settle_default_current`].
    text_event: (Option<usize>, Option<usize>),
    /// `m_parsingStatus.finalBuffer`
    pub(crate) final_buffer: bool,
    /// `m_reenter`
    pub(crate) reenter: bool,
    /// `m_tagLevel`
    pub(crate) tag_level: i32,
    /// `m_tagStack`, innermost last.
    pub(crate) tag_stack: Vec<Tag>,
    /// `m_inheritedBindings`
    pub(crate) inherited_bindings: Option<BindingId>,
    /// `m_nSpecifiedAtts`
    pub(crate) n_specified_atts: i32,
    /// `m_idAttIndex`
    pub(crate) id_att_index: i32,
    /// `m_atts` (its length is `m_attsSize`).
    pub(crate) atts: Vec<Attribute>,
    /// The attribute list of the last start tag, as the start handler gets
    /// it (C: the `XML_Char *` pairs at the front of `m_atts`, their text in
    /// `m_tempPool`). Reused from tag to tag.
    pub(crate) app_atts: AppAtts,
    /// `m_freeTagList`: closed tags whose name buffers the next start tags
    /// reuse.
    pub(crate) free_tags: Vec<Tag>,
    /// The name of the current empty-element tag, reused from tag to tag.
    pub(crate) empty_tag_name: Vec<u8>,
    /// `m_dtd`
    pub(crate) dtd: Dtd,
    /// `m_accounting`
    pub(crate) accounting: Accounting,
    /// The `EXPAT_ACCOUNTING_DEBUG` and `EXPAT_ENTITY_DEBUG` output
    /// (D-074), with `m_entity_stats`; `None` = both off.
    pub(crate) debug: Option<alloc::boxed::Box<DebugOutput>>,

    // Declarations (module 11).
    /// `m_curBase` (`XML_SetBase`, public API).
    pub(crate) cur_base: Option<Vec<u8>>,
    /// `m_doctypeName`
    pub(crate) doctype_name: Option<Vec<u8>>,
    /// `m_doctypeSysid` (`"#"` when no start handler is set).
    pub(crate) doctype_sysid: Option<Vec<u8>>,
    /// `m_doctypePubid`
    pub(crate) doctype_pubid: Option<Vec<u8>>,
    /// `m_useForeignDTD` (`XML_UseForeignDTD`, public API).
    pub(crate) use_foreign_dtd: bool,
    /// `m_isParamEntity`: this parser reads an external parameter entity
    /// (an external entity parser created with a `NULL` context).
    pub(crate) is_param_entity: bool,
    /// `m_parentParser != NULL`: this is an external entity parser. Its
    /// accounting and allocation tracker are the root parser's (moved in
    /// while it runs, [`ExternalEntityParser`]).
    pub(crate) is_child: bool,
    /// The entity value being built when an external parameter entity
    /// referenced inside it is read (C appends to `dtd->entityValuePool`,
    /// which the external entity parser shares); moved into the parameter
    /// entity parser and back.
    pub(crate) pending_value: Vec<u8>,
    /// `m_declEntity`
    pub(crate) decl_entity: Option<EntityRef>,
    /// `m_declNotationName`
    pub(crate) decl_notation_name: Option<Vec<u8>>,
    /// `m_declNotationPublicId`
    pub(crate) decl_notation_public_id: Option<Vec<u8>>,
    /// `m_declElementType`
    pub(crate) decl_element_type: Option<crate::hash::EntryId>,
    /// `m_declAttributeId`
    pub(crate) decl_attribute_id: Option<crate::hash::EntryId>,
    /// `m_declAttributeType`
    pub(crate) decl_attribute_type: Option<Vec<u8>>,
    /// `m_declAttributeIsCdata`
    pub(crate) decl_attribute_is_cdata: bool,
    /// `m_declAttributeIsId`
    pub(crate) decl_attribute_is_id: bool,
    /// `m_groupConnector[0..m_groupSize]`
    pub(crate) group_connector: Vec<u8>,

    // Entity expansion (module 11b).
    /// `m_openInternalEntities`, innermost last.
    pub(crate) open_internal_entities: Vec<entity::OpenEntity>,
    /// `m_openAttributeEntities`, innermost last.
    pub(crate) open_attribute_entities: Vec<entity::OpenEntity>,
    /// `m_openValueEntities`, innermost last.
    pub(crate) open_value_entities: Vec<entity::OpenEntity>,
    /// The length of `m_freeEntities`.
    pub(crate) free_entities: usize,

    // Allocation tracker (module 11c, D-030).
    /// `m_alloc_tracker` and the shadows of C's allocations.
    pub(crate) tracker: Tracker,
    /// Characters of the pool string being built (an attribute value or
    /// entity value) already charged to the tracker.
    pub(crate) charged_len: usize,
}

/// The layout of the reference-count block of the shared control
/// (`Arc<Control>`). [`Parser::try_new`] probes for it and then allocates
/// it with `Arc::new`, which the system allocator test exempts (D-065,
/// D-067).
#[cfg(feature = "internal-api")]
pub fn control_block_layout() -> core::alloc::Layout {
    core::alloc::Layout::new::<(
        core::sync::atomic::AtomicUsize,
        core::sync::atomic::AtomicUsize,
        Control,
    )>()
}

impl Parser {
    /// `XML_ParserCreate(encoding)` (`ns_separator == None`) or
    /// `XML_ParserCreateNS(encoding, sep)`, followed by
    /// `XML_SetHashSalt16Bytes(salt)`.
    ///
    /// The salt is a parameter because this crate has no entropy source of
    /// its own (it is `no_std`); the public API decides where it comes from
    /// (D-023).
    pub fn new(encoding: Option<&[u8]>, ns_separator: Option<u8>, salt: [u8; 16]) -> Self {
        match Self::try_new(encoding, ns_separator, salt) {
            Ok(p) => p,
            Err(NoMemory) => alloc::alloc::handle_alloc_error(core::alloc::Layout::new::<Attribute>()),
        }
    }

    /// [`Parser::new`] that reports a failure of the system allocator
    /// instead of aborting (D-065). The two reference-count blocks (the
    /// shared control and the input buffer) are probed for first, since
    /// stable Rust has no fallible `Arc` constructor (D-067).
    pub fn try_new(
        encoding: Option<&[u8]>,
        ns_separator: Option<u8>,
        salt: [u8; 16],
    ) -> Result<Self, NoMemory> {
        let ns = ns_separator.is_some();
        let protocol_encoding_name = encoding.map(try_copy).transpose()?;
        let atts = try_filled(Attribute::default(), INIT_ATTS_SIZE)?;
        let control = try_arc(Control::default())?;
        let buffer = try_arc(Vec::new())?;
        Ok(Parser {
            buffer,
            has_buffer: false,
            buffer_ptr: 0,
            buffer_end: 0,
            parse_end_byte_index: 0,
            parse_end_ptr: None,
            partial_token_bytes_before: 0,
            bytes_scanned: 0,
            reparse_deferral_enabled: true,
            fifth_edition_names: false,
            last_buffer_request_size: 0,
            event_ptr: None,
            event_end_ptr: None,
            position_ptr: None,
            position: Position::default(),
            located: None,
            handlers: HandlerSet::default(),
            protocol_encoding_name,
            unknown: None,
            unknown_encoding_mem: false,
            ns,
            ns_triplets: false,
            // ASCII_EXCL when namespace processing is off.
            namespace_separator: ns_separator.unwrap_or(b'!'),
            param_entity_parsing: ParamEntityParsing::Never,
            salt: SipKey::from_bytes(salt),
            // `parserInit` initialises the non-namespace encoding without a
            // name, and `initializeEncoding` replaces it before the first scan.
            enc: Enc::Init(InitEncoding::unnamed(false)),
            prolog_state: crate::role::PrologState::new(),
            processor: Processor::PrologInit,
            error_code: Stop::Error(XmlError::None),
            control: Arc::clone(&control),
            text_event: (None, None),
            final_buffer: false,
            reenter: false,
            tag_level: 0,
            tag_stack: Vec::new(),
            inherited_bindings: None,
            n_specified_atts: 0,
            id_att_index: -1,
            atts,
            app_atts: AppAtts::default(),
            free_tags: Vec::new(),
            empty_tag_name: Vec::new(),
            dtd: Dtd::new(),
            accounting: Accounting::default(),
            debug: None,
            cur_base: None,
            doctype_name: None,
            doctype_sysid: None,
            doctype_pubid: None,
            use_foreign_dtd: false,
            is_param_entity: false,
            is_child: false,
            pending_value: Vec::new(),
            decl_entity: None,
            decl_notation_name: None,
            decl_notation_public_id: None,
            decl_element_type: None,
            decl_attribute_id: None,
            decl_attribute_type: None,
            decl_attribute_is_cdata: false,
            decl_attribute_is_id: false,
            group_connector: Vec::new(),
            open_internal_entities: Vec::new(),
            open_attribute_entities: Vec::new(),
            open_value_entities: Vec::new(),
            free_entities: 0,
            tracker: {
                let mut t = Tracker::default();
                t.t.control = tracker::SharedControl(Some(control));
                t.t.charge_creation(encoding.map(<[u8]>::len));
                t
            },
            charged_len: 0,
        })
    }

    /// Sets which handlers are called (the `XML_Set*Handler` functions).
    pub fn set_handlers(&mut self, handlers: HandlerSet) {
        self.handlers = handlers;
    }

    /// `XML_SetReturnNSTriplet`. Like C, it has no effect while a parse is
    /// in progress or suspended.
    pub fn set_return_ns_triplet(&mut self, on: bool) {
        if !self.busy() {
            self.ns_triplets = on;
        }
    }

    /// `parserBusy`: a parse is in progress or suspended.
    pub fn busy(&self) -> bool {
        matches!(self.control.get(), Parsing::Parsing | Parsing::Suspended)
    }

    /// `m_ns_triplets`.
    pub fn return_ns_triplet(&self) -> bool {
        self.ns_triplets
    }

    /// `XML_SetHashSalt16Bytes`: `false` while a parse is in progress or
    /// suspended. A parser that has started keeps the salt its tables
    /// were built with (C's tables are freed by `XML_ParserReset` before a
    /// new salt can be used).
    pub fn set_salt(&mut self, salt: [u8; 16]) -> bool {
        if self.busy() {
            return false;
        }
        if self.control.get() == Parsing::Initialized {
            self.salt = SipKey::from_bytes(salt);
        }
        true
    }

    /// `XML_SetEncoding`: `false` while a parse is in progress or
    /// suspended, or when the copy of the name is refused (C then has no
    /// encoding name at all).
    pub fn set_encoding(&mut self, name: Option<&[u8]>) -> bool {
        if self.busy() {
            return false;
        }
        if let Some(old) = self.protocol_encoding_name.take() {
            self.tracker.t.free(old.len().saturating_add(1));
        }
        if let Some(n) = name {
            let direct = self.direct();
            if !self.tracker.t.alloc(n.len().saturating_add(1), direct) {
                return false;
            }
            let Ok(copy) = try_copy(n) else {
                self.tracker.t.free(n.len().saturating_add(1));
                return false;
            };
            self.protocol_encoding_name = Some(copy);
        }
        true
    }

    /// The protocol encoding name (`XML_SetEncoding`).
    pub fn encoding(&self) -> Option<&[u8]> {
        self.protocol_encoding_name.as_deref()
    }

    /// `m_useForeignDTD`.
    pub fn uses_foreign_dtd(&self) -> bool {
        self.use_foreign_dtd
    }

    /// `m_paramEntityParsing`.
    pub fn param_entity_parsing(&self) -> ParamEntityParsing {
        self.param_entity_parsing
    }

    /// `m_reparseDeferralEnabled`.
    pub fn reparse_deferral_enabled(&self) -> bool {
        self.reparse_deferral_enabled
    }

    /// `XML_ParserReset`: the parser as `XML_ParserCreate(encoding)` (or
    /// `XML_ParserCreateNS`) leaves it, keeping what libexpat keeps: the
    /// namespace setting and separator, `XML_SetReturnNSTriplet`, the
    /// amplification limits of both kinds, and the shared control, so
    /// stop handles stay valid. `false` for an external entity parser
    /// (the caller refuses a call from inside a handler). The memory
    /// limit then applies to what is counted after the reset, as in C;
    /// the count itself starts again from that of a new parser.
    pub fn reset(&mut self, encoding: Option<&[u8]>, salt: [u8; 16]) -> bool {
        if self.is_child {
            return false;
        }
        self.apply_pending();
        let sep = self.ns.then_some(self.namespace_separator);
        // `callUnknownEncodingRelease` before anything else.
        self.free_unknown_encoding();
        if !self
            .tracker
            .t
            .reset_encoding_name(self.tracker.t.creation_name_block(), encoding.map(<[u8]>::len))
        {
            return false;
        }
        let Ok(mut fresh) = Parser::try_new(encoding, sep, salt) else {
            return false;
        };
        let Ok(mut is_free) = try_filled(false, self.dtd.bindings.len()) else {
            return false;
        };
        fresh.ns_triplets = self.ns_triplets;
        fresh.accounting.maximum_amplification_factor = self.accounting.maximum_amplification_factor;
        fresh.accounting.activation_threshold_bytes = self.accounting.activation_threshold_bytes;
        // `parserInit` reads the debug levels again and zeroes the entity
        // statistics.
        fresh.debug = self.debug.as_deref().and_then(|d| crate::fallible::try_box(d.fresh()).ok());
        let _ = fresh.tracker.t.set_maximum_amplification(self.tracker.t.maximum_amplification_factor);
        let _ = fresh.tracker.t.set_activation_threshold(self.tracker.t.activation_threshold_bytes);
        // `moveToFreeBindingList`: C keeps every binding, with its URI
        // buffer, on the free binding list for the next parse.
        let mut free = core::mem::take(&mut self.dtd.free_bindings);
        for id in &free {
            if let Some(f) = is_free.get_mut(id.0) {
                *f = true;
            }
        }
        for (i, f) in is_free.iter().enumerate() {
            if !f {
                free.push(BindingId(i));
            }
        }
        let bindings = core::mem::take(&mut self.dtd.bindings);
        let binding_alloc = core::mem::take(&mut self.tracker.binding_alloc);
        for i in 0..bindings.len() {
            fresh.tracker.t.keep(tracker::BINDING_SIZE);
            fresh.tracker.t.keep(binding_alloc.get(i).copied().unwrap_or(0));
        }
        fresh.dtd.bindings = bindings;
        fresh.dtd.free_bindings = free;
        fresh.tracker.binding_alloc = binding_alloc;
        // C keeps the memory it has and counts against the limit only what
        // is charged after the reset; the new parser's own allocations
        // stand for what C keeps.
        fresh.tracker.t.bytes_allocated_when_last_reset = fresh.tracker.t.bytes_allocated;
        self.control.reset();
        fresh.control = Arc::clone(&self.control);
        fresh.tracker.t.control = tracker::SharedControl(Some(Arc::clone(&self.control)));
        // The memory suite stays; the blocks it holds stand for what C
        // keeps (the new parser's creation is not allocated again).
        fresh.tracker.t.suite = self.tracker.t.suite.clone();
        // `parserInit` keeps the input buffer (`m_buffer`, `m_bufferLim`)
        // and empties it (`m_bufferPtr = m_bufferEnd = m_buffer`), so a
        // pointer from `XML_GetBuffer` before the reset still points into
        // it and `XML_ParseBuffer` may follow without a new request.
        fresh.buffer = core::mem::take(&mut self.buffer);
        fresh.has_buffer = self.has_buffer;
        fresh.buffer_ptr = 0;
        fresh.buffer_end = 0;
        *self = fresh;
        true
    }

    /// Applies the settings a handler changed through the shared control
    /// (`XML_SetBillionLaughsAttackProtection*`,
    /// `XML_SetAllocTracker*`, `XML_SetReparseDeferralEnabled` from inside
    /// a handler). Checked before each token and each event; libexpat
    /// applies them at once, so a change takes effect at the next token
    /// rather than inside the current one.
    #[inline]
    pub(crate) fn apply_pending(&mut self) {
        if self.control.has_pending() {
            self.apply_pending_now();
        }
    }

    #[cold]
    fn apply_pending_now(&mut self) {
        let p = self.control.take_pending();
        if let Some(f) = p.bl_maximum {
            let _ = self.set_billion_laughs_maximum_amplification(f);
        }
        if let Some(b) = p.bl_threshold {
            let _ = self.set_billion_laughs_activation_threshold(b);
        }
        if let Some(f) = p.at_maximum {
            let _ = self.set_alloc_tracker_maximum_amplification(f);
        }
        if let Some(b) = p.at_threshold {
            let _ = self.set_alloc_tracker_activation_threshold(b);
        }
        if let Some(on) = p.reparse_deferral {
            self.reparse_deferral_enabled = on;
        }
    }

    /// Applies a base set from inside a handler ([`Handler::take_base`]).
    /// A copy refused by the allocation tracker leaves the base as it was
    /// (libexpat would have returned `XML_STATUS_ERROR` to the handler).
    pub(crate) fn poll_base<H: Handler>(&mut self, h: &mut H) {
        if let Some(b) = h.take_base() {
            let _ = self.set_base(b.as_deref());
        }
    }

    /// `XML_UseForeignDTD`: `false` (C:
    /// `XML_ERROR_CANT_CHANGE_FEATURE_ONCE_PARSING`) once parsing has
    /// started.
    pub fn use_foreign_dtd(&mut self, on: bool) -> bool {
        if matches!(self.control.get(), Parsing::Parsing | Parsing::Suspended) {
            return false;
        }
        self.use_foreign_dtd = on;
        true
    }

    /// `XML_SetParamEntityParsing`: `false` once parsing has started.
    pub fn set_param_entity_parsing(&mut self, mode: ParamEntityParsing) -> bool {
        if matches!(self.control.get(), Parsing::Parsing | Parsing::Suspended) {
            return false;
        }
        self.param_entity_parsing = mode;
        true
    }

    /// `XML_SetBillionLaughsAttackProtectionMaximumAmplification`
    /// (`xmlparse.c` 3099-3124): `false`, and no change, for NaN or a value
    /// below 1.0. Allowed at any time, like C. (C also refuses it on an
    /// external entity parser, and so does the port.)
    pub fn set_billion_laughs_maximum_amplification(&mut self, factor: f32) -> bool {
        if self.is_child || factor.is_nan() || factor < 1.0 {
            return false;
        }
        self.accounting.maximum_amplification_factor = factor;
        true
    }

    /// `XML_SetBillionLaughsAttackProtectionActivationThreshold`
    /// (`xmlparse.c` 3126-3148): any value, at any time.
    pub fn set_billion_laughs_activation_threshold(&mut self, bytes: u64) -> bool {
        if self.is_child {
            return false;
        }
        self.accounting.activation_threshold_bytes = bytes;
        true
    }

    /// `XML_SetAllocTrackerMaximumAmplification` (`xmlparse.c` 3150-3176):
    /// `false`, and no change, for NaN or a value below 1.0. Allowed at
    /// any time, like C.
    pub fn set_alloc_tracker_maximum_amplification(&mut self, factor: f32) -> bool {
        if self.is_child {
            return false;
        }
        self.tracker.t.set_maximum_amplification(factor)
    }

    /// `XML_SetAllocTrackerActivationThreshold` (`xmlparse.c` 3178-3200):
    /// any value, at any time.
    pub fn set_alloc_tracker_activation_threshold(&mut self, bytes: u64) -> bool {
        if self.is_child {
            return false;
        }
        self.tracker.t.set_activation_threshold(bytes)
    }

    /// The allocation tracker: bytes charged so far (an upper bound of
    /// what libexpat has allocated at the same point, D-030) and the
    /// limits.
    pub fn alloc_tracker(&self) -> &AllocTracker {
        &self.tracker.t
    }

    /// Allocation failure injection (tests only): see
    /// [`AllocTracker::fail_allocations_after`]. Counts from this call on;
    /// external entity parsers created later share the count.
    pub fn fail_allocations_after(&mut self, calls: Option<u64>) {
        self.tracker.t.fail_allocations_after(calls);
    }

    /// Starts (or stops) recording the tracker's events
    /// ([`AllocTracker::log_events`], D-034).
    pub fn log_tracker_events(&mut self, on: bool) {
        self.tracker.t.log_events(on);
    }

    /// The number of tracker events recorded so far.
    pub fn tracker_events_len(&self) -> usize {
        self.tracker.t.events.as_ref().map_or(0, Vec::len)
    }

    /// The tracker events recorded so far (and stops recording).
    pub fn take_tracker_events(&mut self) -> Vec<tracker::TrackerEvent> {
        self.tracker.t.events.take().unwrap_or_default()
    }

    /// Charges the characters of `out` (the current string of pool
    /// `pool`) not charged yet: converted by `poolAppend` (`converted`,
    /// whole characters per block) or appended by `poolAppendChar`. C
    /// appends to the pool as it goes; the port charges after each token,
    /// before the next amplification check, with that token's mode.
    pub(crate) fn charge_current(&mut self, pool: tracker::Pool, out: &[u8], converted: bool) -> Result<(), Stop> {
        if out.len() > self.charged_len {
            let direct = self.direct();
            let tail = out.get(self.charged_len..).unwrap_or_default();
            let (p, mut heap) = self.tracker.pool(pool, direct);
            let r = if converted {
                p.append_text(&mut heap, tail)
            } else {
                p.append_chars(&mut heap, tail.len())
            };
            r.map_err(|_| Stop::Error(XmlError::NoMemory))?;
            self.charged_len = out.len();
        }
        Ok(())
    }

    /// `poolChop` of the current string of pool `pool` (a trailing space
    /// already charged).
    pub(crate) fn chop_current(&mut self, pool: tracker::Pool) {
        let direct = self.direct();
        let (p, _) = self.tracker.pool(pool, direct);
        p.chop();
        self.charged_len = self.charged_len.saturating_sub(1);
    }

    /// Ends the current string of pool `pool`: its NUL (if `nul`), then
    /// `poolFinish` (`keep`) or `poolDiscard`.
    pub(crate) fn finish_current(&mut self, pool: tracker::Pool, nul: bool, keep: bool) -> Result<(), Stop> {
        let direct = self.direct();
        let (p, mut heap) = self.tracker.pool(pool, direct);
        self.charged_len = 0;
        if nul {
            p.append_chars(&mut heap, 1).map_err(|_| Stop::Error(XmlError::NoMemory))?;
        }
        if keep {
            p.finish();
        } else {
            p.discard();
        }
        Ok(())
    }

    /// `accountingDiffTolerated` for the token `buf[from..to]` read by
    /// this parser: an external entity parser's bytes are never direct
    /// (`isDirect` needs the root parser), they count as indirect. A
    /// refusal is reported as `accountingOnAbort` at the caller's line.
    #[inline]
    #[track_caller]
    pub(crate) fn diff_tolerated(
        &mut self,
        tok: crate::tok::Scan,
        buf: &[u8],
        from: usize,
        to: usize,
        account: Account,
    ) -> bool {
        self.apply_pending();
        let counted = if self.is_child && account == Account::Direct {
            Account::EntityExpansion
        } else {
            account
        };
        let bytes = to.saturating_sub(from);
        if self.debug.is_none() {
            return self.accounting.diff_tolerated(tok, bytes, counted);
        }
        let before = (self.accounting.count_bytes_direct, self.accounting.count_bytes_indirect);
        let ok = self.accounting.diff_tolerated(tok, bytes, counted);
        let after = (self.accounting.count_bytes_direct, self.accounting.count_bytes_indirect);
        let loc = core::panic::Location::caller();
        let skipped = account == Account::None
            || matches!(
                tok,
                crate::tok::Scan::Invalid
                    | crate::tok::Scan::Partial
                    | crate::tok::Scan::PartialChar
                    | crate::tok::Scan::None
            );
        if let Some(d) = self.debug.as_deref() {
            // An overflow of the counter returns before the report.
            if !skipped && (ok || before != after) {
                let c = self.debug_counts(0);
                debug::report_diff(d, &c, buf.get(from..to).unwrap_or_default(), bytes, account == Account::Direct, loc);
            }
            if !ok {
                let c = self.debug_counts(0);
                debug::report_abort(d, &c, loc);
            }
        }
        ok
    }

    /// The counters `accountingReportStats` shows, with
    /// `extra_indirect_bytes` folded in.
    pub(crate) fn debug_counts(&self, extra_indirect_bytes: u64) -> debug::Counts {
        debug::Counts {
            direct: self.accounting.count_bytes_direct,
            indirect: self.accounting.count_bytes_indirect.saturating_add(extra_indirect_bytes),
            amplification: self.accounting.amplification_with(extra_indirect_bytes),
        }
    }

    /// `accountingOnAbort(parser, extra_indirect_bytes, __LINE__)` outside
    /// [`Parser::diff_tolerated`].
    #[track_caller]
    pub(crate) fn debug_abort(&self, extra_indirect_bytes: u64) {
        if let Some(d) = self.debug.as_deref() {
            let c = self.debug_counts(extra_indirect_bytes);
            debug::report_abort(d, &c, core::panic::Location::caller());
        }
    }

    /// `entityTrackingReportStats` for the entity `r` (`action` is one of
    /// `"OPEN "`, `"CLOSE"`, `"START"`, `"STOP "`).
    #[track_caller]
    pub(crate) fn debug_entity(&self, r: EntityRef, action: &str) {
        let Some(d) = self.debug.as_deref() else {
            return;
        };
        let (is_param, scanned, text_len, expanded) = match self.dtd.entity(r) {
            Some(e) => (
                e.is_param,
                e.scan_pos,
                e.text.as_ref().map_or(0, |t| t.len()),
                e.expanded_size,
            ),
            None => (false, 0, 0, 0),
        };
        let view = debug::EntityView {
            name: self.dtd.entity_name(r),
            is_param,
            scanned,
            text_len,
            expanded,
        };
        debug::report_entity(d, &view, action, core::panic::Location::caller());
    }

    /// `entityTrackingOnOpen`.
    #[track_caller]
    pub(crate) fn debug_entity_open(&mut self, r: EntityRef) {
        if let Some(d) = self.debug.as_deref_mut() {
            debug::count_open(d);
            self.debug_entity(r, "OPEN ");
        }
    }

    /// `entityTrackingOnClose`.
    #[track_caller]
    pub(crate) fn debug_entity_close(&mut self, r: EntityRef) {
        if self.debug.is_some() {
            self.debug_entity(r, "CLOSE");
            if let Some(d) = self.debug.as_deref_mut() {
                debug::count_shallower(d);
            }
        }
    }

    /// `currentDepth++` of the entity statistics.
    pub(crate) fn debug_deeper(&mut self) {
        if let Some(d) = self.debug.as_deref_mut() {
            debug::count_deeper(d);
        }
    }

    /// `currentDepth--` of the entity statistics.
    pub(crate) fn debug_shallower(&mut self) {
        if let Some(d) = self.debug.as_deref_mut() {
            debug::count_shallower(d);
        }
    }

    /// Sets or removes the diagnostic output (D-074).
    pub fn set_debug_output(&mut self, output: Option<DebugOutput>) -> Result<(), crate::heap::NoMemory> {
        self.debug = match output {
            Some(d) => Some(crate::fallible::try_box(d)?),
            None => None,
        };
        Ok(())
    }

    /// `countBytesDirect`, the denominator of both amplification checks.
    pub(crate) fn direct(&self) -> u64 {
        self.accounting.count_bytes_direct
    }

    /// `XML_SetBase`: the base passed to the declaration and external
    /// entity handlers from now on. C copies a non-`NULL` base into the
    /// DTD's string pool (`poolCopyString`), which counts against the
    /// memory limit; `Err` is C's `XML_STATUS_ERROR` when that copy fails,
    /// and leaves the base unchanged.
    pub fn set_base(&mut self, base: Option<&[u8]>) -> Result<(), crate::heap::NoMemory> {
        match base {
            Some(b) => {
                let copy = try_copy(b)?;
                let direct = self.direct();
                self.tracker.copy(tracker::Pool::Dtd, b.len(), direct)?;
                self.cur_base = Some(copy);
            }
            None => self.cur_base = None,
        }
        Ok(())
    }

    /// `XML_GetBase`.
    pub fn base(&self) -> Option<&[u8]> {
        self.cur_base.as_deref()
    }

    /// `XML_SetReparseDeferralEnabled`.
    pub fn set_reparse_deferral_enabled(&mut self, enabled: bool) {
        self.reparse_deferral_enabled = enabled;
    }

    /// Classifies name characters by XML 1.0 Fifth Edition (`on`) or by
    /// the Fourth Edition classes libexpat uses (the default). Not part of
    /// libexpat. `false`, and no change, while a parse is under way or on
    /// an external entity parser, which takes its parent's setting.
    pub fn set_fifth_edition_names(&mut self, on: bool) -> bool {
        if self.is_child || matches!(self.control.get(), Parsing::Parsing | Parsing::Suspended) {
            return false;
        }
        self.fifth_edition_names = on;
        true
    }

    /// Whether [`Parser::set_fifth_edition_names`] is on.
    pub fn fifth_edition_names(&self) -> bool {
        self.fifth_edition_names
    }

    /// `XML_GetErrorCode`.
    pub fn error_code(&self) -> Stop {
        self.error_code
    }

    /// `XML_GetSpecifiedAttributeCount`.
    pub fn specified_attribute_count(&self) -> i32 {
        self.n_specified_atts
    }

    /// `XML_GetIdAttributeIndex`.
    pub fn id_attribute_index(&self) -> i32 {
        self.id_att_index
    }

    /// `m_parsingStatus.parsing`.
    pub fn parsing_status(&self) -> Parsing {
        self.control.get()
    }

    /// The billion-laughs counters.
    pub fn accounting(&self) -> &Accounting {
        &self.accounting
    }

    /// The state of the input buffer.
    pub fn buffer_state(&self) -> BufferState {
        let off = |p: Option<usize>| match (self.has_buffer, p) {
            (true, Some(p)) => p as i64,
            _ => -1,
        };
        BufferState {
            buffer_ptr: off(Some(self.buffer_ptr)),
            buffer_end: off(Some(self.buffer_end)),
            buffer_lim: off(Some(self.buffer.len())),
            partial_token_bytes_before: self.partial_token_bytes_before,
            last_buffer_request_size: self.last_buffer_request_size,
            parse_end_byte_index: self.parse_end_byte_index,
            event_ptr: off(self.event_ptr),
            position_ptr: off(self.position_ptr),
        }
    }

    /// `XML_GetCurrentByteIndex64`.
    pub fn current_byte_index(&self) -> i64 {
        match (self.event_ptr, self.parse_end_ptr) {
            (Some(ev), Some(pe)) => (self.parse_end_byte_index as i64)
                .wrapping_sub((pe as i64).wrapping_sub(ev as i64)),
            // C computes with a NULL `m_parseEndPtr`, which never happens
            // while `m_eventPtr` is set.
            (Some(ev), None) => (self.parse_end_byte_index as i64).wrapping_add(ev as i64),
            (None, _) => -1,
        }
    }

    /// The decided encoding (`m_encoding` once it is not the initial
    /// encoding), or `None` while the encoding is undecided.
    pub(crate) fn decided_enc(&self) -> Option<AnyEnc> {
        match self.enc {
            Enc::Init(_) => None,
            Enc::Known(k) => Some(self.known_enc(k)),
            Enc::Unknown => self.unknown.clone().map(AnyEnc::Unknown),
        }
    }

    /// A built-in encoding with the parser's name rules.
    pub(crate) fn known_enc(&self, k: Known) -> AnyEnc {
        if self.fifth_edition_names {
            AnyEnc::Fifth(k)
        } else {
            AnyEnc::Known(k)
        }
    }

    /// `XML_GetCurrentByteCount64`.
    pub fn current_byte_count(&self) -> u64 {
        match (self.event_ptr, self.event_end_ptr) {
            (Some(ev), Some(end)) => (end as u64).wrapping_sub(ev as u64),
            _ => 0,
        }
    }

    /// `XML_GetInputContext64`: the input buffer up to `m_bufferEnd` and
    /// the offset of the current event in it, or `None` where C returns
    /// `NULL` (no current event, or no buffer).
    pub fn input_context(&self) -> Option<(&[u8], usize)> {
        let ev = self.event_ptr?;
        if !self.has_buffer {
            return None;
        }
        Some((self.buffer.get(..self.buffer_end).unwrap_or_default(), ev))
    }

    /// Brings `m_position` up to `m_eventPtr` (the first half of
    /// `XML_GetCurrentLineNumber64` and `XML_GetCurrentColumnNumber64`).
    fn update_position_to_event(&mut self) {
        let (Some(ev), Some(pos)) = (self.event_ptr, self.position_ptr) else {
            return;
        };
        if ev >= pos {
            self.update_position(pos, ev);
            self.position_ptr = Some(ev);
        }
    }

    /// `XmlUpdatePosition(m_encoding, buffer + from, buffer + to, &m_position)`.
    fn update_position(&mut self, from: usize, to: usize) {
        let mut pos = self.position;
        self.advance_position(from, to, &mut pos);
        self.position = pos;
    }

    /// `XmlUpdatePosition(m_encoding, buffer + from, buffer + to, pos)`.
    fn advance_position(&self, from: usize, to: usize, pos: &mut Position) {
        let buf = self.buffer.get(..to).unwrap_or(&self.buffer);
        match self.enc {
            Enc::Init(init) => init.update_position(buf, from, pos),
            Enc::Known(Known::Normal(e)) => update_position(&e, buf, from, pos),
            Enc::Known(Known::Utf16(e)) => update_position(&e, buf, from, pos),
            Enc::Unknown => {
                if let Some(u) = &self.unknown {
                    update_position(&u.enc, buf, from, pos);
                }
            }
        }
    }

    /// The line and column of the current event, as
    /// `XML_GetCurrentLineNumber64` and `XML_GetCurrentColumnNumber64`
    /// return them inside a handler when the application asks at every
    /// event. The count resumes from the previous event of the same call
    /// (`located`), and `position` and `position_ptr` are left as they are,
    /// so the position after the call does not depend on whether event
    /// positions were reported.
    pub fn event_position(&mut self) -> Position {
        let Some(ev) = self.event_ptr else {
            return self.located.map_or(self.position, |(_, p)| p);
        };
        let (from, mut pos) = match (self.located, self.position_ptr) {
            (Some((at, p)), _) if at <= ev => (at, p),
            (Some((_, p)), _) => return p,
            (None, Some(pp)) if pp <= ev => (pp, self.position),
            (None, _) => return self.position,
        };
        self.advance_position(from, ev, &mut pos);
        self.located = Some((ev, pos));
        pos
    }

    /// Reports the current event's position to `h` before the event, when
    /// [`HandlerSet::event_position`] is set.
    pub(crate) fn locate<H: Handler>(&mut self, h: &mut H) {
        self.settle_default_current();
        self.apply_pending();
        self.poll_base(h);
        if self.handlers.event_position {
            let pos = self.event_position();
            h.event_position(
                pos.line_number.wrapping_add(1),
                pos.column_number,
                self.current_byte_index(),
            );
        }
        if self.handlers.event_text {
            self.report_event_text(h);
        }
        if self.handlers.event_input {
            let count = self.current_byte_count();
            match self.input_context() {
                Some((buffer, offset)) => h.event_input(buffer, Some(offset), count),
                None => h.event_input(&[], None, count),
            }
        }
    }

    /// Applies an `XML_DefaultCurrent` call made by the handler of the
    /// event reported last, if the parser is still at that event: when
    /// the document's text is converted, `reportDefault` leaves
    /// `m_eventPtr` at the end of the event (an event of an internal
    /// entity, or of a UTF-8 document, is left as it was).
    fn settle_default_current(&mut self) {
        if !self.control.take_default_current() {
            return;
        }
        let converts = match self.enc {
            Enc::Known(Known::Normal(n)) => !n.is_utf8(),
            Enc::Known(Known::Utf16(_)) | Enc::Unknown => true,
            Enc::Init(_) => false,
        };
        if converts
            && self.open_internal_entities.is_empty()
            && (self.event_ptr, self.event_end_ptr) == self.text_event
        {
            self.event_ptr = self.event_end_ptr;
        }
    }

    /// The text `XML_DefaultCurrent` would pass to the default handler
    /// now: the innermost open internal entity's event in the internal
    /// encoding, or else the document's event in `m_encoding`, converted
    /// to UTF-8 through the 1024-byte data buffer as in `reportDefault`.
    fn report_event_text<H: Handler>(&mut self, h: &mut H) {
        let slice = |text: &[u8], s: Option<usize>, e: Option<usize>| -> (usize, usize) {
            let s = s.unwrap_or(0).min(text.len());
            let e = e.unwrap_or(s).clamp(s, text.len());
            (s, e)
        };
        if let Some(open) = self.open_internal_entities.last() {
            let text = self
                .dtd
                .entity(open.entity)
                .and_then(|e| e.text.clone());
            let text: &[u8] = text.as_deref().map_or(&[], |t| t);
            let (s, e) = slice(text, open.internal_event_ptr, open.internal_event_end_ptr);
            h.event_text(&[text.get(s..e).unwrap_or_default()]);
            return;
        }
        self.text_event = (self.event_ptr, self.event_end_ptr);
        let (s, e) = slice(&self.buffer, self.event_ptr, self.event_end_ptr);
        let raw = self.buffer.get(s..e).unwrap_or_default();
        match self.enc {
            Enc::Known(Known::Normal(n)) if !n.is_utf8() => event_pieces(h, &n, raw),
            Enc::Known(Known::Utf16(u)) => event_pieces(h, &u, raw),
            Enc::Unknown => match self.unknown.clone() {
                Some(u) => event_pieces(h, &u.enc, raw),
                None => h.event_text(&[raw]),
            },
            _ => h.event_text(&[raw]),
        }
    }

    /// `XML_GetCurrentLineNumber64`.
    pub fn current_line_number(&mut self) -> u64 {
        self.update_position_to_event();
        self.position.line_number.wrapping_add(1)
    }

    /// `XML_GetCurrentColumnNumber64`.
    pub fn current_column_number(&mut self) -> u64 {
        self.update_position_to_event();
        self.position.column_number
    }

    /// `startParsing`: the implicit `xml` prefix binding when namespace
    /// processing is on (the salt is always set, see [`Parser::new`]).
    fn start_parsing(&mut self) -> bool {
        // The implicit context is only set for the root parser; external
        // entity parsers inherit it (C skips `startParsing` for them).
        if self.is_child {
            return true;
        }
        if self.ns {
            return self.set_implicit_context();
        }
        true
    }

    /// `XML_Parse64` (and `XML_Parse`, whose `int` length the C interface
    /// checks): parses `s`; `is_final` marks the last piece.
    ///
    /// As in libexpat 2.11.0, the first call of a document parses `s` where
    /// it is, without copying it into the parser's buffer first; only what
    /// the next call needs (the unparsed rest and up to
    /// `XML_CONTEXT_BYTES` before it) is copied afterwards. Later calls go
    /// through [`Parser::get_buffer64`] and [`Parser::parse_buffer64`].
    pub fn parse<H: Handler>(&mut self, h: &mut H, s: &[u8], is_final: bool) -> Status {
        match self.control.get() {
            Parsing::Suspended => {
                self.error_code = XmlError::Suspended.into();
                return Status::Error;
            }
            Parsing::Finished => {
                self.error_code = XmlError::Finished.into();
                return Status::Error;
            }
            Parsing::Initialized => {
                if !self.start_parsing() {
                    self.error_code = XmlError::NoMemory.into();
                    return Status::Error;
                }
                self.control.set(Parsing::Parsing);
            }
            Parsing::Parsing => {}
        }
        // Is this the first parse on the document (that has no chance at
        // any past context bytes anyway)?
        if self.parse_end_byte_index == 0 {
            return self.parse_in_place(h, s, is_final);
        }
        let len = s.len();
        let Some(buf) = self.get_buffer64(len) else {
            return Status::Error;
        };
        if let Some(dst) = buf.get_mut(..len) {
            dst.copy_from_slice(s);
        }
        self.parse_buffer64(h, len, is_final)
    }

    /// The first-call branch of `XML_Parse64`: the processors read `s`
    /// itself through a temporary buffer (C points `m_buffer`,
    /// `m_bufferPtr`, `m_bufferEnd` and `m_bufferLim` at `s` for the call),
    /// then the parser's own buffer takes what the next call needs.
    fn parse_in_place<H: Handler>(&mut self, h: &mut H, s: &[u8], is_final: bool) -> Status {
        let len = s.len();
        // Detect overflow (a+b > MAX <==> b > MAX-a)
        if len as u64 > u64::MAX - self.parse_end_byte_index {
            self.error_code = XmlError::NoMemory.into();
            self.event_ptr = None;
            self.event_end_ptr = None;
            self.processor = Processor::Error;
            return Status::Error;
        }
        // The temporary buffer holds a copy of `s` (C uses `s` itself); a
        // refusal of the global allocator is reported as C reports a
        // failed buffer allocation (D-061).
        let Ok(copy) = try_copy(s) else {
            self.error_code = XmlError::NoMemory.into();
            return Status::Error;
        };
        if crate::fallible::probe_arc::<Vec<u8>>().is_err() {
            self.error_code = XmlError::NoMemory.into();
            return Status::Error;
        }
        // Though this isn't a buffer request, we assume that `len` is the
        // app's preferred buffer fill size, and therefore save it here.
        self.last_buffer_request_size = len;
        self.parse_end_byte_index += len as u64;
        self.position_ptr = Some(0);
        self.located = None;
        self.final_buffer = is_final;
        self.control.set_final_buffer(is_final);
        // C's event pointers still point into the old buffer, never into
        // `s`, so for the checks after the call they count as unset.
        self.event_ptr = None;
        self.event_end_ptr = None;

        // Fake presence of a buffer for the processors and for the
        // functions that read the buffer pointers.
        let saved = (
            core::mem::replace(&mut self.buffer, Arc::new(copy)),
            self.has_buffer,
            self.buffer_ptr,
            self.buffer_end,
        );
        self.has_buffer = true;
        self.buffer_ptr = 0;
        self.buffer_end = len;
        self.parse_end_ptr = Some(len);

        let mut end = 0;
        let result = self.call_processor(h, 0, len, &mut end);

        if let Err(e) = result {
            self.error_code = e;
            // Do we need to rescue `m_eventPtr`? It cannot keep pointing
            // into `s` after the call.
            let rescue = self.event_ptr.filter(|&ev| ev <= len);
            if let (Some(ev), Some(pos)) = (rescue, self.position_ptr) {
                self.update_position(pos, ev);
            }
            self.restore_buffer(saved);
            if let Some(ev) = rescue {
                let rewind_by = len - ev;
                // Ensure presence of a buffer so that `m_eventPtr` can
                // point into it.
                if !self.has_buffer && !self.internal_get_buffer64(1) {
                    self.error_code = e;
                    self.event_ptr = None;
                    self.event_end_ptr = None;
                    self.processor = Processor::Error;
                    return Status::Error;
                }
                self.event_ptr = Some(self.buffer_ptr);
                self.event_end_ptr = Some(self.buffer_ptr);
                self.position_ptr = Some(self.buffer_ptr);
                self.parse_end_ptr = Some(self.buffer_ptr);
                // To make `XML_GetCurrentByteIndex64` work:
                self.parse_end_byte_index -= rewind_by as u64;
            } else {
                self.event_ptr = None;
                self.event_end_ptr = None;
                self.position_ptr = None;
            }
            self.located = None;
            self.processor = Processor::Error;
            return Status::Error;
        }
        self.error_code = XmlError::None.into();

        let useful = self.is_inside_entity()
            .then_some(self.event_ptr)
            .flatten()
            .filter(|&ev| ev <= end);
        let event_context_size = useful.map_or(0, |ev| end - ev);
        let event_len = match (useful, self.event_end_ptr) {
            (Some(ev), Some(ee)) => ee.wrapping_sub(ev).min(event_context_size),
            _ => 0,
        };

        let status = match self.control.get() {
            Parsing::Suspended => Status::Suspended,
            Parsing::Initialized | Parsing::Parsing => {
                if is_final {
                    self.control.set(Parsing::Finished);
                }
                Status::Ok
            }
            Parsing::Finished => Status::Ok,
        };

        if let Some(pos) = self.position_ptr {
            self.update_position(pos, end);
        }
        self.restore_buffer(saved);

        let n_left_over = len - end;
        let context_size = XML_CONTEXT_BYTES.max(event_context_size);
        let bytes_to_copy = if context_size > len - n_left_over {
            len
        } else {
            context_size + n_left_over
        };
        if bytes_to_copy > 0 {
            if !self.internal_get_buffer64(bytes_to_copy) {
                self.event_ptr = None;
                self.event_end_ptr = None;
                self.located = None;
                self.processor = Processor::Error;
                return Status::Error;
            }
            // The buffer was empty and this is the first parse: nothing to
            // preserve, so the bytes go to the start of the buffer.
            let tail = s.get(len - bytes_to_copy..).unwrap_or_default();
            let copied = self
                .buffer_mut()
                .and_then(|b| b.get_mut(..bytes_to_copy))
                .map(|dst| dst.copy_from_slice(tail));
            if copied.is_none() {
                self.error_code = XmlError::NoMemory.into();
                self.event_ptr = None;
                self.event_end_ptr = None;
                self.located = None;
                self.processor = Processor::Error;
                return Status::Error;
            }
        } else if !self.has_buffer && !self.internal_get_buffer64(1) {
            // Ensure presence of a buffer so that `m_eventPtr` can point
            // into it.
            self.event_ptr = None;
            self.event_end_ptr = None;
            self.located = None;
            self.processor = Processor::Error;
            return Status::Error;
        }
        self.buffer_ptr = bytes_to_copy - n_left_over;
        self.buffer_end = bytes_to_copy;
        self.position_ptr = Some(self.buffer_ptr);
        self.parse_end_ptr = Some(self.buffer_end);
        let ev = self.buffer_ptr - event_context_size;
        self.event_ptr = Some(ev);
        self.event_end_ptr = Some(ev + event_len);
        self.located = None;
        status
    }

    /// Puts back the buffer that [`Parser::parse_in_place`] replaced.
    fn restore_buffer(&mut self, saved: (Arc<Vec<u8>>, bool, usize, usize)) {
        let (buffer, has_buffer, buffer_ptr, buffer_end) = saved;
        self.buffer = buffer;
        self.has_buffer = has_buffer;
        self.buffer_ptr = buffer_ptr;
        self.buffer_end = buffer_end;
    }

    /// `isInsideEntity`: an internal, attribute or value entity is open.
    fn is_inside_entity(&self) -> bool {
        !self.open_internal_entities.is_empty()
            || !self.open_attribute_entities.is_empty()
            || !self.open_value_entities.is_empty()
    }

    /// `advanceEventPtr`: after a call that leaves the parser waiting for
    /// more input, moves `m_eventPtr` to `m_bufferPtr` when it is unset or
    /// points into the buffer before it (libexpat 2.11.0).
    fn advance_event_ptr(&mut self) {
        if !self.has_buffer || self.is_inside_entity() {
            return;
        }
        if self.event_ptr.is_none_or(|ev| ev < self.buffer_ptr) {
            self.event_ptr = Some(self.buffer_ptr);
            if self.event_end_ptr.is_some_and(|ee| ee < self.buffer_ptr) {
                self.event_end_ptr = Some(self.buffer_ptr);
            }
        }
    }

    /// `XML_GetBuffer`: [`Parser::get_buffer64`] for an `int` length; a
    /// negative one fails with `XML_ERROR_NO_MEMORY`.
    pub fn get_buffer(&mut self, len: i32) -> Option<&mut [u8]> {
        let Ok(len) = usize::try_from(len) else {
            self.error_code = XmlError::NoMemory.into();
            return None;
        };
        self.get_buffer64(len)
    }

    /// `XML_GetBuffer64`: space for `len` more bytes of input at the end
    /// of the buffer, to be committed with [`Parser::parse_buffer64`].
    /// `None` sets the error code.
    pub fn get_buffer64(&mut self, len: usize) -> Option<&mut [u8]> {
        if !self.reserve_buffer(len) {
            return None;
        }
        self.buffer_space(len)
    }

    /// The space [`Parser::get_buffer64`] returns after a successful
    /// [`Parser::reserve_buffer`] for the same `len`.
    pub fn buffer_space(&mut self, len: usize) -> Option<&mut [u8]> {
        let end = self.buffer_end;
        self.buffer_mut()?.get_mut(end..end.checked_add(len)?)
    }

    /// The input buffer for writing: a copy when a handler still reads the
    /// shared one, `None` when that copy cannot be allocated (D-061).
    fn buffer_mut(&mut self) -> Option<&mut Vec<u8>> {
        if Arc::get_mut(&mut self.buffer).is_none() {
            let copy = try_copy(&self.buffer).ok()?;
            crate::fallible::probe_arc::<Vec<u8>>().ok()?;
            self.set_buffer(copy);
        }
        Arc::get_mut(&mut self.buffer)
    }

    /// Replaces the input buffer, in place when nothing else holds it.
    /// When a handler still holds it, the caller has probed for the new
    /// `Arc` with [`crate::fallible::probe_arc`] (D-067).
    fn set_buffer(&mut self, new: Vec<u8>) {
        if let Some(b) = Arc::get_mut(&mut self.buffer) {
            *b = new;
        } else {
            self.buffer = Arc::new(new);
        }
    }

    /// The work of `XML_GetBuffer64` without the returned pointer: checks
    /// the parsing status, records `len` as the application's preferred
    /// fill size, and makes room for `len` more bytes, or returns `false`
    /// and sets the error code.
    pub fn reserve_buffer(&mut self, len: usize) -> bool {
        match self.control.get() {
            Parsing::Suspended => {
                self.error_code = XmlError::Suspended.into();
                return false;
            }
            Parsing::Finished => {
                self.error_code = XmlError::Finished.into();
                return false;
            }
            Parsing::Initialized | Parsing::Parsing => {}
        }
        // Whether or not the request succeeds, `len` seems to be the app's
        // preferred buffer fill size; remember it.
        self.last_buffer_request_size = len;
        self.internal_get_buffer64(len)
    }

    /// `internalGetBuffer64`: makes room for `len` more bytes without
    /// checking the parsing status or recording `len`; `false` sets the
    /// error code.
    fn internal_get_buffer64(&mut self, len: usize) -> bool {
        let lim = self.buffer.len();
        let free = if self.has_buffer { lim - self.buffer_end } else { 0 };
        if len <= free && self.has_buffer {
            return true;
        }
        let left_unparsed = if self.has_buffer {
            self.buffer_end - self.buffer_ptr
        } else {
            0
        };
        let Some(needed) = len.checked_add(left_unparsed) else {
            self.error_code = XmlError::NoMemory.into();
            return false;
        };
        let parsed = if self.has_buffer { self.buffer_ptr } else { 0 };
        let keep = parsed.min(XML_CONTEXT_BYTES);
        let Some(needed) = needed.checked_add(keep) else {
            self.error_code = XmlError::NoMemory.into();
            return false;
        };
        if self.has_buffer && needed <= lim {
            if keep < parsed {
                let offset = parsed - keep;
                let end = self.buffer_end;
                let Some(b) = self.buffer_mut() else {
                    self.error_code = XmlError::NoMemory.into();
                    return false;
                };
                b.copy_within(offset..end, 0);
                self.buffer_end -= offset;
                self.buffer_ptr -= offset;
            }
        } else {
            let mut size = if lim == 0 { INIT_BUFFER_SIZE } else { lim };
            while size < needed && size <= usize::MAX / 2 {
                size *= 2;
            }
            if size < needed {
                self.error_code = XmlError::NoMemory.into();
                return false;
            }
            // C allocates the input buffer with the plain `malloc_fcn`,
            // outside the allocation tracker ("to leave limiting the input
            // size to the application"), so the port does not charge it
            // either; it frees the old buffer after copying.
            // The Rust memory before the suite's call (D-061).
            let Ok(mut new_buf) = try_filled(0u8, size) else {
                self.error_code = XmlError::NoMemory.into();
                return false;
            };
            // A handler still reading the shared buffer: `set_buffer`
            // below creates a new `Arc` (D-067).
            if Arc::get_mut(&mut self.buffer).is_none()
                && crate::fallible::probe_arc::<Vec<u8>>().is_err()
            {
                self.error_code = XmlError::NoMemory.into();
                return false;
            }
            if !self.tracker.t.untracked_malloc(size) {
                self.error_code = XmlError::NoMemory.into();
                return false;
            }
            if self.has_buffer {
                self.tracker.t.untracked_free(self.buffer.len());
                let from = self.buffer_ptr - keep;
                let n = self.buffer_end - from;
                if let (Some(dst), Some(src)) =
                    (new_buf.get_mut(..n), self.buffer.get(from..self.buffer_end))
                {
                    dst.copy_from_slice(src);
                }
                self.buffer_end = n;
                self.buffer_ptr = keep;
            } else {
                self.buffer_end = 0;
                self.buffer_ptr = 0;
            }
            self.set_buffer(new_buf);
            self.has_buffer = true;
        }
        self.event_ptr = None;
        self.event_end_ptr = None;
        self.position_ptr = None;
        true
    }

    /// `XML_ParseBuffer`: [`Parser::parse_buffer64`] for an `int` length;
    /// a negative one fails with `XML_ERROR_INVALID_ARGUMENT`.
    pub fn parse_buffer<H: Handler>(&mut self, h: &mut H, len: i32, is_final: bool) -> Status {
        let Ok(len) = usize::try_from(len) else {
            self.error_code = XmlError::InvalidArgument.into();
            return Status::Error;
        };
        self.parse_buffer64(h, len, is_final)
    }

    /// `XML_ParseBuffer64`: parses `len` bytes written into the space that
    /// [`Parser::get_buffer64`] returned.
    pub fn parse_buffer64<H: Handler>(&mut self, h: &mut H, len: usize, is_final: bool) -> Status {
        match self.control.get() {
            Parsing::Suspended => {
                self.error_code = XmlError::Suspended.into();
                return Status::Error;
            }
            Parsing::Finished => {
                self.error_code = XmlError::Finished.into();
                return Status::Error;
            }
            Parsing::Initialized => {
                if !self.has_buffer {
                    self.error_code = XmlError::NoBuffer.into();
                    return Status::Error;
                }
                if !self.start_parsing() {
                    self.error_code = XmlError::NoMemory.into();
                    return Status::Error;
                }
                self.control.set(Parsing::Parsing);
            }
            Parsing::Parsing => {}
        }
        let free = if self.has_buffer {
            self.buffer.len() - self.buffer_end
        } else {
            0
        };
        if len > free {
            self.error_code = XmlError::InvalidArgument.into();
            return Status::Error;
        }
        if len as u64 > u64::MAX - self.parse_end_byte_index {
            self.error_code = XmlError::NoMemory.into();
            self.event_ptr = None;
            self.event_end_ptr = None;
            self.processor = Processor::Error;
            return Status::Error;
        }
        let start = self.buffer_ptr;
        self.position_ptr = Some(start);
        self.located = None;
        self.buffer_end += len;
        self.parse_end_ptr = Some(self.buffer_end);
        self.parse_end_byte_index += len as u64;
        self.final_buffer = is_final;
        self.control.set_final_buffer(is_final);

        let mut end_ptr = start;
        let result = self.call_processor(h, start, self.buffer_end, &mut end_ptr);
        self.buffer_ptr = end_ptr;
        if let Err(e) = result {
            self.error_code = e;
            self.event_end_ptr = self.event_ptr;
            self.processor = Processor::Error;
            return Status::Error;
        }
        self.error_code = XmlError::None.into();
        let status = match self.control.get() {
            Parsing::Suspended => Status::Suspended,
            Parsing::Initialized | Parsing::Parsing => {
                if is_final {
                    self.control.set(Parsing::Finished);
                    return Status::Ok;
                }
                Status::Ok
            }
            Parsing::Finished => Status::Ok,
        };
        if let Some(pos) = self.position_ptr {
            self.update_position(pos, self.buffer_ptr);
        }
        self.position_ptr = Some(self.buffer_ptr);
        self.advance_event_ptr();
        status
    }

    /// `XML_StopParser`: [`Control::stop`], storing the error code when it
    /// refuses.
    pub fn stop_parser(&mut self, resumable: bool) -> Status {
        match self.control.stop(resumable) {
            Ok(()) => Status::Ok,
            Err(e) => {
                self.error_code = e.into();
                Status::Error
            }
        }
    }

    /// `XML_ResumeParser`: continues a parse that a handler suspended,
    /// from where it stopped.
    pub fn resume_parser<H: Handler>(&mut self, h: &mut H) -> Status {
        if self.control.get() != Parsing::Suspended {
            self.error_code = XmlError::NotSuspended.into();
            return Status::Error;
        }
        self.control.set(Parsing::Parsing);
        // C keeps `m_positionPtr` here; the event count starts again from it.
        self.located = None;
        let start = self.buffer_ptr;
        let end = self.parse_end_ptr.unwrap_or(start);
        let mut end_ptr = start;
        let result = self.call_processor(h, start, end, &mut end_ptr);
        self.buffer_ptr = end_ptr;
        if let Err(e) = result {
            self.error_code = e;
            self.event_end_ptr = self.event_ptr;
            self.processor = Processor::Error;
            return Status::Error;
        }
        self.error_code = XmlError::None.into();
        let status = match self.control.get() {
            Parsing::Suspended => Status::Suspended,
            Parsing::Initialized | Parsing::Parsing => {
                if self.final_buffer {
                    self.control.set(Parsing::Finished);
                    return Status::Ok;
                }
                Status::Ok
            }
            Parsing::Finished => Status::Ok,
        };
        if let Some(pos) = self.position_ptr {
            self.update_position(pos, self.buffer_ptr);
        }
        self.position_ptr = Some(self.buffer_ptr);
        self.advance_event_ptr();
        status
    }

    /// `callProcessor`, then any `XML_DefaultCurrent` left to apply.
    fn call_processor<H: Handler>(
        &mut self,
        h: &mut H,
        start: usize,
        end: usize,
        end_ptr: &mut usize,
    ) -> Result<(), Stop> {
        let result = self.process_range(h, start, end, end_ptr);
        self.settle_default_current();
        self.apply_pending();
        self.poll_base(h);
        result
    }

    /// `callProcessor`: runs the processors on `buffer[start..end]`, with
    /// the reparse-deferral heuristic.
    fn process_range<H: Handler>(
        &mut self,
        h: &mut H,
        start: usize,
        end: usize,
        end_ptr: &mut usize,
    ) -> Result<(), Stop> {
        self.apply_pending();
        let have_now = end - start;
        if self.reparse_deferral_enabled && !self.final_buffer {
            // Heuristic: don't try to parse a partial token again until the
            // amount of available data has increased significantly...
            let had_before = self.partial_token_bytes_before;
            // ...but *do* try anyway if we're close to causing a
            // reallocation.
            let mut available = if self.has_buffer { self.buffer_ptr } else { 0 };
            available -= available.min(XML_CONTEXT_BYTES);
            if self.has_buffer {
                available += self.buffer.len() - self.buffer_end;
            }
            let enough = have_now >= had_before.saturating_mul(2)
                || self.last_buffer_request_size > available;
            if !enough {
                *end_ptr = start;
                return Ok(());
            }
        }
        self.bytes_scanned = self.bytes_scanned.wrapping_add(have_now as u64);
        // The processors read the buffer while they update the parser.
        let buffer = Arc::clone(&self.buffer);
        let buf = buffer.get(..end).unwrap_or(&buffer);
        *end_ptr = start;
        let ret = loop {
            let ret = self.run_processor(h, buf, *end_ptr, end_ptr);
            // Make parsing status (and in particular XML_SUSPENDED) take
            // precedence over re-enter flag when they disagree.
            if self.control.get() != Parsing::Parsing {
                self.reenter = false;
            }
            if !self.reenter {
                break ret;
            }
            self.reenter = false;
            if ret.is_err() {
                break ret;
            }
        };
        drop(buffer);
        if ret.is_ok() {
            // If we consumed nothing, remember what we had on this parse
            // attempt.
            self.partial_token_bytes_before = if *end_ptr == start { have_now } else { 0 };
        }
        ret
    }

    /// `parser->m_processor(parser, start, end, endPtr)`.
    fn run_processor<H: Handler>(
        &mut self,
        h: &mut H,
        buf: &[u8],
        start: usize,
        end_ptr: &mut usize,
    ) -> Result<(), Stop> {
        match self.processor {
            Processor::PrologInit => self.prolog_init_processor(h, buf, start, end_ptr),
            Processor::Prolog => self.prolog_processor(h, buf, start, end_ptr),
            Processor::ExternalEntityInit => self.external_entity_init_processor(h, buf, start, end_ptr),
            Processor::ExternalEntityInit2 => self.external_entity_init_processor2(h, buf, start, end_ptr),
            Processor::ExternalEntityInit3 => self.external_entity_init_processor3(h, buf, start, end_ptr),
            Processor::ExternalParEntInit => self.external_par_ent_init_processor(h, buf, start, end_ptr),
            Processor::ExternalParEnt => self.external_par_ent_processor(h, buf, start, end_ptr),
            Processor::EntityValueInit => self.entity_value_init_processor(h, buf, start, end_ptr),
            Processor::EntityValue => self.entity_value_processor(h, buf, start, end_ptr),
            Processor::IgnoreSection => self.ignore_section_processor(h, buf, start, end_ptr),
            Processor::Content => self.content_processor(h, buf, start, end_ptr),
            Processor::ExternalEntityContent => self.external_entity_content_processor(h, buf, start, end_ptr),
            Processor::CdataSection => self.cdata_section_processor(h, buf, start, end_ptr),
            Processor::Epilog => self.epilog_processor(h, buf, start, end_ptr),
            // `internalEntityProcessor` ignores `s`, `end` and `nextPtr`.
            Processor::InternalEntity => self.internal_entity_processor(h),
            // `errorProcessor` returns `m_errorCode`, which a later call
            // that the reparse-deferral heuristic skipped may have reset to
            // XML_ERROR_NONE; then it succeeds, like C.
            Processor::Error => match self.error_code {
                Stop::Error(XmlError::None) => Ok(()),
                e => Err(e),
            },
        }
    }
}

/// [`Handler::event_text`] for text that needs converting: the pieces of
/// UTF-8 that `reportDefault` writes to its 1024-byte data buffer.
fn event_pieces<E: Encoding, H: Handler>(h: &mut H, enc: &E, raw: &[u8]) {
    // Without the memory for the pieces, the handler gets no text
    // (D-061).
    let Ok(pieces) = event_pieces_utf8(enc, raw) else {
        return;
    };
    let (out, ends) = pieces;
    let Ok(mut pieces) = try_with_capacity(ends.len()) else {
        return;
    };
    let mut from = 0;
    for end in ends {
        pieces.push(out.get(from..end).unwrap_or_default());
        from = end;
    }
    h.event_text(&pieces);
}

/// The UTF-8 text of [`event_pieces`] and where each piece ends.
fn event_pieces_utf8<E: Encoding>(
    enc: &E,
    raw: &[u8],
) -> Result<(Vec<u8>, Vec<usize>), crate::heap::NoMemory> {
    let mut out = Vec::new();
    let mut ends = Vec::new();
    let mut s = 0;
    loop {
        let mut data = [0u8; INIT_DATA_BUF_SIZE];
        let r = enc.to_utf8(raw.get(s..).unwrap_or_default(), &mut data);
        s += r.read;
        out.try_extend(data.get(..r.written).unwrap_or_default())?;
        ends.try_push(out.len())?;
        if matches!(r.result, ConvertResult::Completed | ConvertResult::InputIncomplete) {
            return Ok((out, ends));
        }
    }
}
