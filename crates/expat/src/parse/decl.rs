//! The roles of a document type declaration in `doProlog`: the doctype
//! itself, element declarations with their content models, attribute-list
//! declarations with default values (`defineAttribute`), entity
//! declarations with their values (`storeEntityValue`), notations and
//! parameter entity references.

use crate::fallible::{try_copy, try_copy_opt};
use crate::fallible::TryGrow;
use alloc::vec::Vec;

use super::accounting::Account;
use super::dtd::EntityRef;
use super::entity::EntityType;
use super::error::{Stop, XmlError};
use super::model::{ContentModel, ContentQuant, ContentType};
use super::prolog::to_utf8;
use super::tracker::Pool;
use super::{Handler, ParamEntityParsing, Parser};
use crate::encode::utf8_encode;
use crate::role::Role;
use crate::tok::{
    Encoding, Scan, Tok, char_ref_number, entity_value_tok, is_public_id, predefined_entity_name,
};

/// `externalSubsetName`: the name of the parameter entity that stands for
/// the external subset.
pub(crate) const EXTERNAL_SUBSET_NAME: &[u8] = b"#";

/// `normalizePublicId`: white space (space, CR, LF) runs become one
/// space; leading and trailing white space is removed.
pub(crate) fn normalize_public_id(s: &[u8]) -> Result<Vec<u8>, crate::heap::NoMemory> {
    let mut out: Vec<u8> = crate::fallible::try_with_capacity(s.len())?;
    for &c in s {
        match c {
            0x20 | 0xD | 0xA => {
                if !out.is_empty() && out.last() != Some(&0x20) {
                    out.try_push(0x20)?;
                }
            }
            _ => out.try_push(c)?,
        }
    }
    if out.last() == Some(&0x20) {
        out.pop();
    }
    Ok(out)
}

/// The bytes `buf[from..to]` (empty if out of range).
fn bytes(buf: &[u8], from: usize, to: usize) -> &[u8] {
    buf.get(from..to).unwrap_or_default()
}

/// Does the attribute type need a closing parenthesis (enumerated or
/// `NOTATION` type)?
fn is_enumerated_type(t: &[u8]) -> bool {
    t.first() == Some(&b'(') || t.starts_with(b"NO")
}

/// The fixed attribute type names of `doProlog`.
fn attribute_type_name(role: Role) -> Option<&'static [u8]> {
    Some(match role {
        Role::AttributeTypeCdata => b"CDATA",
        Role::AttributeTypeId => b"ID",
        Role::AttributeTypeIdref => b"IDREF",
        Role::AttributeTypeIdrefs => b"IDREFS",
        Role::AttributeTypeEntity => b"ENTITY",
        Role::AttributeTypeEntities => b"ENTITIES",
        Role::AttributeTypeNmtoken => b"NMTOKEN",
        Role::AttributeTypeNmtokens => b"NMTOKENS",
        _ => return None,
    })
}

/// The quantifier of a content-model role.
fn quant_of(role: Role) -> ContentQuant {
    match role {
        Role::ContentElementOpt | Role::GroupCloseOpt => ContentQuant::Opt,
        Role::ContentElementRep | Role::GroupCloseRep => ContentQuant::Rep,
        Role::ContentElementPlus | Role::GroupClosePlus => ContentQuant::Plus,
        _ => ContentQuant::None,
    }
}

impl Parser {
    /// `getElementType` for `buf[s..end]`.
    fn get_element_type<E: Encoding>(
        &mut self,
        enc: &E,
        buf: &[u8],
        s: usize,
        end: usize,
    ) -> Result<crate::hash::EntryId, Stop> {
        let name = to_utf8(enc, bytes(buf, s, end))?;
        let salt = self.salt;
        let direct = self.direct();
        self.dtd
            .element_type(&salt, &mut self.tracker, direct, &name)
            .map_err(|_| XmlError::NoMemory.into())
    }

    /// The literal `buf[s..next]` without its quotes, converted.
    fn literal<E: Encoding>(
        enc: &E,
        buf: &[u8],
        s: usize,
        next: usize,
    ) -> Result<Vec<u8>, crate::heap::NoMemory> {
        let m = E::MINBPC;
        to_utf8(enc, bytes(buf, s + m, next.saturating_sub(m)))
    }

    /// `XmlIsPublicId`; on failure `m_eventPtr` points at the bad
    /// character.
    fn check_public_id<E: Encoding>(
        &mut self,
        enc: &E,
        buf: &[u8],
        s: usize,
        next: usize,
    ) -> Result<(), Stop> {
        if let Err(bad) = is_public_id(enc, bytes(buf, 0, next), s) {
            self.ev(enc, Some(bad));
            return Err(XmlError::Publicid.into());
        }
        Ok(())
    }

    /// The name of the element type being declared.
    fn decl_element_name(&self) -> Result<Vec<u8>, crate::heap::NoMemory> {
        try_copy(
            self.decl_element_type
                .and_then(|id| self.dtd.element_types.key(id))
                .unwrap_or_default(),
        )
    }

    /// Calls the attribute-list declaration handler for the attribute
    /// being declared (C: the common tail of the four value roles).
    fn report_attlist<H: Handler>(
        &mut self,
        h: &mut H,
        dflt: Option<&[u8]>,
        is_required: bool,
    ) -> Result<(), Stop> {
        let Some(t) = self.decl_attribute_type.as_mut() else {
            return Ok(());
        };
        if is_enumerated_type(t) {
            t.try_push(b')')?;
            // `)` and the NUL in `m_tempPool`, then `poolFinish`.
            let direct = self.accounting.count_bytes_direct;
            let (p, mut heap) = self.tracker.pool(Pool::Temp, direct);
            p.append_chars(&mut heap, 2)
                .map_err(|_| Stop::Error(XmlError::NoMemory))?;
            p.finish();
        }
        let elname = self.decl_element_name()?;
        let attname = try_copy(
            self.decl_attribute_id
                .and_then(|id| self.dtd.attribute_ids.key(id))
                .unwrap_or_default(),
        )?;
        let att_type = try_copy_opt(&self.decl_attribute_type)?.unwrap_or_default();
        self.locate(h);
        h.attlist_decl(&elname, &attname, &att_type, dflt, is_required);
        self.tracker.temp_pool.clear();
        Ok(())
    }

    /// Handles a role of a document type declaration (the cases of
    /// `doProlog`'s switch from `XML_ROLE_DOCTYPE_NAME` on). `s..next` is
    /// the token, `t` its kind.
    #[allow(clippy::too_many_arguments)] // reason: the state doProlog passes to each case.
    pub(crate) fn dtd_role<E: Encoding, H: Handler>(
        &mut self,
        h: &mut H,
        enc: &E,
        buf: &[u8],
        role: Role,
        t: Tok,
        s: usize,
        next: usize,
        allow_closing_doctype: bool,
    ) -> Result<bool, Stop> {
        self.poll_base(h);
        let m = E::MINBPC;
        let salt = self.salt;
        let no_mem = |_| Stop::Error(XmlError::NoMemory);
        // C's `handleDefault`: cleared where a declaration handler takes
        // the token.
        let mut hd = true;
        match role {
            Role::DoctypeName => {
                if self.handlers.start_doctype_decl {
                    let name = to_utf8(enc, bytes(buf, s, next))?;
                    // `m_doctypeName` lives in `m_tempPool`.
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Temp, &name, direct).map_err(no_mem)?;
                    self.doctype_name = Some(name);
                    self.doctype_pubid = None;
                    hd = false;
                }
                // Always initialize to NULL.
                self.doctype_sysid = None;
            }
            Role::DoctypeInternalSubset => {
                if self.handlers.start_doctype_decl {
                    let name = self.doctype_name.take().unwrap_or_default();
                    self.locate(h);
                    h.start_doctype_decl(
                        &name,
                        self.doctype_sysid.as_deref(),
                        self.doctype_pubid.as_deref(),
                        true,
                    );
                    // C clears the temporary pool here; the system id
                    // pointer stays non-NULL and is only tested later.
                    self.tracker.temp_pool.clear();
                    hd = false;
                }
            }
            Role::DoctypePublicId | Role::EntityPublicId => {
                if role == Role::DoctypePublicId {
                    self.use_foreign_dtd = false;
                    let r = self
                        .dtd
                        .external_subset_entity(&salt, &mut self.tracker, self.accounting.count_bytes_direct)
                        .map_err(no_mem)?;
                    self.decl_entity = Some(r);
                    self.dtd.has_param_entity_refs = true;
                }
                self.check_public_id(enc, buf, s, next)?;
                if role == Role::DoctypePublicId && self.handlers.start_doctype_decl {
                    let lit = Self::literal(enc, buf, s, next)?;
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Temp, &lit, direct).map_err(no_mem)?;
                    self.doctype_pubid = Some(normalize_public_id(&lit)?);
                    hd = false;
                }
                if self.dtd.keep_processing
                    && let Some(r) = self.decl_entity
                {
                    // `poolStoreString(&dtd->pool, ...)` of the literal,
                    // normalised in place, then `poolFinish`: the pool
                    // keeps the literal's length (D-034 stage 2; the port
                    // charged the normalised length before, an under-count).
                    let lit = Self::literal(enc, buf, s, next)?;
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Dtd, &lit, direct).map_err(no_mem)?;
                    let id = normalize_public_id(&lit)?;
                    if let Some(e) = self.dtd.entity_mut(r) {
                        e.public_id = Some(id);
                    }
                    // Not for a document type public id.
                    if self.handlers.entity_decl && role == Role::EntityPublicId {
                        hd = false;
                    }
                }
            }
            Role::DoctypeClose => {
                if !allow_closing_doctype {
                    // Must not close doctype from within expanded
                    // parameter entities.
                    return Err(XmlError::InvalidToken.into());
                }
                if let Some(name) = self.doctype_name.take() {
                    self.locate(h);
                    h.start_doctype_decl(
                        &name,
                        self.doctype_sysid.as_deref(),
                        self.doctype_pubid.as_deref(),
                        false,
                    );
                    self.tracker.temp_pool.clear();
                    hd = false;
                }
                if self.doctype_sysid.is_some() || self.use_foreign_dtd {
                    // The external subset (or the foreign DTD) is read only
                    // by the external entity reference handler
                    // (`xmlparse.c` 5702-5745).
                    let had_param_entity_refs = self.dtd.has_param_entity_refs;
                    self.dtd.has_param_entity_refs = true;
                    if self.param_entity_parsing != ParamEntityParsing::Never && self.handlers.external_entity_ref {
                        self.read_external_subset(h)?;
                        if !self.dtd.param_entity_read && self.doctype_sysid.is_none() {
                            // No external subset after all.
                            self.dtd.has_param_entity_refs = had_param_entity_refs;
                        }
                    }
                    self.use_foreign_dtd = false;
                }
                if self.handlers.end_doctype_decl {
                    self.locate(h);
                    h.end_doctype_decl();
                    hd = false;
                }
            }
            Role::AttlistElementName => {
                self.decl_element_type = Some(self.get_element_type(enc, buf, s, next)?);
                hd = !(self.dtd.keep_processing && self.handlers.attlist_decl);
            }
            Role::AttributeName => {
                let name = to_utf8(enc, bytes(buf, s, next))?;
                let direct = self.direct();
                self.decl_attribute_id = Some(
                    self.dtd
                        .attribute_id(&salt, &mut self.tracker, direct, self.ns, &name)
                        .map_err(no_mem)?,
                );
                self.decl_attribute_is_cdata = false;
                self.decl_attribute_type = None;
                self.decl_attribute_is_id = false;
                hd = !(self.dtd.keep_processing && self.handlers.attlist_decl);
            }
            Role::AttributeTypeCdata
            | Role::AttributeTypeId
            | Role::AttributeTypeIdref
            | Role::AttributeTypeIdrefs
            | Role::AttributeTypeEntity
            | Role::AttributeTypeEntities
            | Role::AttributeTypeNmtoken
            | Role::AttributeTypeNmtokens => {
                match role {
                    Role::AttributeTypeCdata => self.decl_attribute_is_cdata = true,
                    Role::AttributeTypeId => self.decl_attribute_is_id = true,
                    _ => {}
                }
                self.decl_attribute_type = attribute_type_name(role).map(crate::fallible::try_copy).transpose()?;
                hd = !(self.dtd.keep_processing && self.handlers.attlist_decl);
            }
            Role::AttributeEnumValue | Role::AttributeNotationValue => {
                if self.dtd.keep_processing && self.handlers.attlist_decl {
                    let prefix: &[u8] = if self.decl_attribute_type.is_some() {
                        b"|"
                    } else if role == Role::AttributeNotationValue {
                        b"NOTATION("
                    } else {
                        b"("
                    };
                    let value = to_utf8(enc, bytes(buf, s, next))?;
                    // The type string grows in `m_tempPool`: the prefix
                    // (`poolAppendString`), then the value (`poolAppend`).
                    let direct = self.direct();
                    let (p, mut heap) = self.tracker.pool(Pool::Temp, direct);
                    p.append_chars(&mut heap, prefix.len()).map_err(no_mem)?;
                    p.append_text(&mut heap, &value).map_err(no_mem)?;
                    let t = self.decl_attribute_type.get_or_insert_with(Vec::new);
                    t.try_extend(prefix)?;
                    t.try_extend(&value)?;
                    hd = false;
                }
            }
            Role::ImpliedAttributeValue | Role::RequiredAttributeValue => {
                if self.dtd.keep_processing {
                    if let (Some(et), Some(att)) = (self.decl_element_type, self.decl_attribute_id) {
                        let direct = self.direct();
                        self.dtd
                            .define_attribute(
                                &mut self.tracker,
                                direct,
                                et,
                                att,
                                self.decl_attribute_is_cdata,
                                self.decl_attribute_is_id,
                                None,
                            )
                            .map_err(no_mem)?;
                    }
                    if self.handlers.attlist_decl && self.decl_attribute_type.is_some() {
                        self.ev_end(enc, Some(s));
                        self.report_attlist(h, None, role == Role::RequiredAttributeValue)?;
                        hd = false;
                    }
                }
            }
            Role::DefaultAttributeValue | Role::FixedAttributeValue => {
                if self.dtd.keep_processing {
                    let value = self.store_attribute_value(
                        enc,
                        buf,
                        self.decl_attribute_is_cdata,
                        s + m,
                        next - m,
                        Account::None,
                        true,
                    )?;
                    // ID attributes aren't allowed to have a default.
                    if let (Some(et), Some(att)) = (self.decl_element_type, self.decl_attribute_id) {
                        let direct = self.direct();
                        self.dtd
                            .define_attribute(
                                &mut self.tracker,
                                direct,
                                et,
                                att,
                                self.decl_attribute_is_cdata,
                                false,
                                Some(crate::fallible::try_copy(&value)?),
                            )
                            .map_err(no_mem)?;
                    }
                    if self.handlers.attlist_decl && self.decl_attribute_type.is_some() {
                        self.ev_end(enc, Some(s));
                        self.report_attlist(h, Some(&value), role == Role::FixedAttributeValue)?;
                        hd = false;
                    }
                }
            }
            Role::EntityValue => {
                if self.dtd.keep_processing {
                    // This stores the replacement text of m_declEntity.
                    let mut text = Vec::new();
                    self.charged_len = 0;
                    let result = self.call_store_entity_value(h, enc, buf, s + m, next - m, &mut text, Account::None);
                    // libexpat 2.10.0 (#1415): an error stops here, before
                    // the entity gets a text or the declaration handler is
                    // called; the pool's partial string is discarded.
                    if let Err(e) = result {
                        self.finish_current(Pool::EntityValue, false, false)?;
                        return Err(e);
                    }
                    // Every token's characters are charged by now.
                    debug_assert_eq!(self.charged_len, text.len());
                    // `dtd->entityValuePool` has no block when the value
                    // stored nothing (xmlparse.c 7126-7129): the text is
                    // then NULL.
                    let has_block = {
                        let direct = self.direct();
                        let (p, _) = self.tracker.pool(Pool::EntityValue, direct);
                        p.has_block()
                    };
                    if let Some(r) = self.decl_entity {
                        // The shared text's `Arc` is probed for before the
                        // pool keeps the string (D-067).
                        if has_block && crate::fallible::probe_arc::<alloc::vec::Vec<u8>>().is_err() {
                            self.finish_current(Pool::EntityValue, false, false)?;
                            return Err(XmlError::NoMemory.into());
                        }
                        self.finish_current(Pool::EntityValue, false, true)?;
                        let text = has_block.then(|| alloc::sync::Arc::new(text));
                        let mut info = None;
                        if let Some(e) = self.dtd.entity_mut(r) {
                            e.text = text.clone();
                            // `scanPtr = textPtr`
                            e.scan_pos = 0;
                            info = Some(e.is_param);
                        }
                        if self.handlers.entity_decl
                            && let Some(is_param) = info
                        {
                            self.ev_end(enc, Some(s));
                            // Check if the follow-up cast to (int) would be
                            // truncating (libexpat 2.11.0).
                            if text.as_ref().is_some_and(|t| i32::try_from(t.len()).is_err()) {
                                return Err(XmlError::NoMemory.into());
                            }
                            let name = try_copy(self.dtd.entity_name(r))?;
                            self.locate(h);
                            h.entity_decl(
                                &name,
                                is_param,
                                text.as_deref().map(|t| &t[..]),
                                self.cur_base.as_deref(),
                                None,
                                None,
                                None,
                            );
                            hd = false;
                        }
                    } else {
                        self.finish_current(Pool::EntityValue, false, false)?;
                    }
                }
            }
            Role::DoctypeSystemId | Role::EntitySystemId => {
                if role == Role::DoctypeSystemId {
                    self.use_foreign_dtd = false;
                    self.dtd.has_param_entity_refs = true;
                    self.doctype_sysid = Some(if self.handlers.start_doctype_decl {
                        let lit = Self::literal(enc, buf, s, next)?;
                        let direct = self.direct();
                        self.tracker.store_text(Pool::Temp, &lit, direct).map_err(no_mem)?;
                        hd = false;
                        lit
                    } else {
                        // Makes m_doctypeSysid non-NULL when no start
                        // handler is set.
                        try_copy(EXTERNAL_SUBSET_NAME)?
                    });
                    if self.param_entity_parsing == ParamEntityParsing::Never {
                        self.check_not_standalone(h)?;
                    }
                    if self.decl_entity.is_none() {
                        let r = self
                            .dtd
                            .external_subset_entity(&salt, &mut self.tracker, self.accounting.count_bytes_direct)
                            .map_err(no_mem)?;
                        if let Some(e) = self.dtd.entity_mut(r) {
                            e.public_id = None;
                        }
                        self.decl_entity = Some(r);
                    }
                }
                if self.dtd.keep_processing
                    && let Some(r) = self.decl_entity
                {
                    let sysid = Self::literal(enc, buf, s, next)?;
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Dtd, &sysid, direct).map_err(no_mem)?;
                    let base = try_copy_opt(&self.cur_base)?;
                    if let Some(e) = self.dtd.entity_mut(r) {
                        e.system_id = Some(sysid);
                        e.base = base;
                    }
                    // Not for a document type system id.
                    if self.handlers.entity_decl && role == Role::EntitySystemId {
                        hd = false;
                    }
                }
            }
            Role::EntityComplete => {
                if self.dtd.keep_processing
                    && let Some(r) = self.decl_entity
                    && self.handlers.entity_decl
                {
                    self.ev_end(enc, Some(s));
                    let name = try_copy(self.dtd.entity_name(r))?;
                    self.locate(h);
                    if let Some(e) = self.dtd.entity(r) {
                        h.entity_decl(
                            &name,
                            e.is_param,
                            None,
                            e.base.as_deref(),
                            e.system_id.as_deref(),
                            e.public_id.as_deref(),
                            None,
                        );
                    }
                    hd = false;
                }
            }
            Role::EntityNotationName => {
                if self.dtd.keep_processing
                    && let Some(r) = self.decl_entity
                {
                    let notation = to_utf8(enc, bytes(buf, s, next))?;
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Dtd, &notation, direct).map_err(no_mem)?;
                    if let Some(e) = self.dtd.entity_mut(r) {
                        e.notation = Some(notation);
                    }
                    let name = try_copy(self.dtd.entity_name(r))?;
                    if self.handlers.unparsed_entity_decl || self.handlers.entity_decl {
                        self.ev_end(enc, Some(s));
                        hd = false;
                        self.locate(h);
                    }
                    if let Some(e) = self.dtd.entity(r) {
                        if self.handlers.unparsed_entity_decl {
                            h.unparsed_entity_decl(
                                &name,
                                e.base.as_deref(),
                                e.system_id.as_deref(),
                                e.public_id.as_deref(),
                                e.notation.as_deref().unwrap_or_default(),
                            );
                        } else if self.handlers.entity_decl {
                            h.entity_decl(
                                &name,
                                false,
                                None,
                                e.base.as_deref(),
                                e.system_id.as_deref(),
                                e.public_id.as_deref(),
                                e.notation.as_deref(),
                            );
                        }
                    }
                }
            }
            Role::GeneralEntityName | Role::ParamEntityName => {
                let is_param = role == Role::ParamEntityName;
                if !is_param && predefined_entity_name(enc, bytes(buf, 0, next), s).is_some() {
                    self.decl_entity = None;
                } else if self.dtd.keep_processing {
                    let name = to_utf8(enc, bytes(buf, s, next))?;
                    let (r, created) = self
                        .dtd
                        .declare_entity(&salt, &mut self.tracker, self.accounting.count_bytes_direct, is_param, &name)
                        .map_err(no_mem)?;
                    if created {
                        // If we have a parent parser or are reading an
                        // internal parameter entity, then the entity
                        // declaration is not considered "internal".
                        let is_internal = !(self.is_child || self.in_internal_entity());
                        if let Some(e) = self.dtd.entity_mut(r) {
                            e.public_id = None;
                            e.is_param = is_param;
                            e.is_internal = is_internal;
                        }
                        self.decl_entity = Some(r);
                        hd = !self.handlers.entity_decl;
                    } else {
                        self.decl_entity = None;
                    }
                } else {
                    self.decl_entity = None;
                }
            }
            Role::NotationName => {
                self.decl_notation_public_id = None;
                self.decl_notation_name = None;
                if self.handlers.notation_decl {
                    let name = to_utf8(enc, bytes(buf, s, next))?;
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Temp, &name, direct).map_err(no_mem)?;
                    self.decl_notation_name = Some(name);
                    hd = false;
                }
            }
            Role::NotationPublicId => {
                self.check_public_id(enc, buf, s, next)?;
                // A name is only stored when the handler is set.
                if self.decl_notation_name.is_some() {
                    let lit = Self::literal(enc, buf, s, next)?;
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Temp, &lit, direct).map_err(no_mem)?;
                    self.decl_notation_public_id = Some(normalize_public_id(&lit)?);
                    hd = false;
                }
            }
            Role::NotationSystemId => {
                if let Some(name) = try_copy_opt(&self.decl_notation_name)?
                    && self.handlers.notation_decl
                {
                    let sysid = Self::literal(enc, buf, s, next)?;
                    let direct = self.direct();
                    self.tracker.store_text(Pool::Temp, &sysid, direct).map_err(no_mem)?;
                    self.ev_end(enc, Some(s));
                    self.locate(h);
                    h.notation_decl(
                        &name,
                        self.cur_base.as_deref(),
                        Some(&sysid),
                        self.decl_notation_public_id.as_deref(),
                    );
                    hd = false;
                }
                self.tracker.temp_pool.clear();
            }
            Role::NotationNoSystemId => {
                if let Some(pubid) = try_copy_opt(&self.decl_notation_public_id)?
                    && self.handlers.notation_decl
                {
                    let name = try_copy_opt(&self.decl_notation_name)?.unwrap_or_default();
                    self.ev_end(enc, Some(s));
                    self.locate(h);
                    h.notation_decl(&name, self.cur_base.as_deref(), None, Some(&pubid));
                    hd = false;
                }
                self.tracker.temp_pool.clear();
            }
            Role::GroupOpen => {
                let level = self.prolog_state.level as usize;
                let direct = self.direct();
                self.tracker.group(level, direct).map_err(no_mem)?;
                if self.group_connector.len() <= level {
                    self.group_connector.try_resize(level + 1, 0)?;
                }
                if let Some(c) = self.group_connector.get_mut(level) {
                    *c = 0;
                }
                if self.dtd.in_eldecl {
                    self.tracker
                        .scaffold_part(self.dtd.scaff_count, direct)
                        .map_err(no_mem)?;
                    let myindex = self.dtd.next_scaffold_part()?;
                    let lvl = self.dtd.scaff_level;
                    self.tracker.scaffold_level(lvl, direct).map_err(no_mem)?;
                    if self.dtd.scaff_index.len() <= lvl {
                        self.dtd.scaff_index.try_resize(lvl + 1, 0)?;
                    }
                    if let Some(i) = self.dtd.scaff_index.get_mut(lvl) {
                        *i = myindex;
                    }
                    self.dtd.scaff_level += 1;
                    if let Some(sc) = self.dtd.scaffold.get_mut(myindex) {
                        sc.kind = ContentType::Seq;
                    }
                    hd = !self.handlers.element_decl;
                }
            }
            Role::GroupSequence | Role::GroupChoice => {
                let level = self.prolog_state.level as usize;
                let cur = self.group_connector.get(level).copied().unwrap_or(0);
                if role == Role::GroupSequence {
                    if cur == b'|' {
                        return Err(XmlError::Syntax.into());
                    }
                    hd = !(self.dtd.in_eldecl && self.handlers.element_decl);
                } else {
                    if cur == b',' {
                        return Err(XmlError::Syntax.into());
                    }
                    if self.dtd.in_eldecl && cur == 0 {
                        // libexpat master (D-075): no open group.
                        if self.dtd.scaff_level == 0 {
                            return Err(XmlError::Syntax.into());
                        }
                        let top = self.current_scaffold_group();
                        if let Some(sc) = self.dtd.scaffold.get_mut(top)
                            && sc.kind != ContentType::Mixed
                        {
                            sc.kind = ContentType::Choice;
                            hd = !self.handlers.element_decl;
                        }
                    }
                }
                if let Some(c) = self.group_connector.get_mut(level) {
                    *c = if role == Role::GroupSequence { b',' } else { b'|' };
                }
            }
            Role::ParamEntityRef | Role::InnerParamEntityRef => {
                hd = self.param_entity_ref(h, enc, buf, role, s, next)?;
            }
            Role::ElementName => {
                // libexpat master (D-075): `<!ELEMENT ...>` does not nest,
                // also not across parsers that share the DTD.
                if self.dtd.in_eldecl {
                    return Err(XmlError::Syntax.into());
                }
                if self.handlers.element_decl {
                    self.decl_element_type = Some(self.get_element_type(enc, buf, s, next)?);
                    self.dtd.scaff_level = 0;
                    self.dtd.scaff_count = 0;
                    self.dtd.in_eldecl = true;
                    hd = false;
                }
            }
            Role::ContentAny | Role::ContentEmpty => {
                if self.dtd.in_eldecl {
                    if self.handlers.element_decl {
                        // C allocates the model with the plain `malloc_fcn`
                        // (outside the tracker): one `XML_Content`.
                        if !self.tracker.t.content_model_malloc(super::c_layout::XML_CONTENT) {
                            return Err(XmlError::NoMemory.into());
                        }
                        let kind = if role == Role::ContentAny {
                            ContentType::Any
                        } else {
                            ContentType::Empty
                        };
                        self.ev_end(enc, Some(s));
                        let name = self.decl_element_name()?;
                        self.locate(h);
                        let model = ContentModel::leaf(kind)?;
                        h.element_decl(&name, &model);
                        hd = false;
                    }
                    self.dtd.in_eldecl = false;
                }
            }
            Role::ContentPcdata => {
                if self.dtd.in_eldecl {
                    if self.dtd.scaff_level == 0 {
                        return Err(XmlError::Syntax.into());
                    }
                    let top = self.current_scaffold_group();
                    if let Some(sc) = self.dtd.scaffold.get_mut(top) {
                        sc.kind = ContentType::Mixed;
                    }
                    hd = !self.handlers.element_decl;
                }
            }
            Role::ContentElement
            | Role::ContentElementOpt
            | Role::ContentElementRep
            | Role::ContentElementPlus => {
                if self.dtd.in_eldecl {
                    let quant = quant_of(role);
                    let nxt = if quant == ContentQuant::None { next } else { next - m };
                    let direct = self.direct();
                    self.tracker
                        .scaffold_part(self.dtd.scaff_count, direct)
                        .map_err(no_mem)?;
                    let myindex = self.dtd.next_scaffold_part()?;
                    let el = self.get_element_type(enc, buf, s, nxt)?;
                    let name = try_copy(self.dtd.element_types.key(el).unwrap_or_default())?;
                    // Detect and prevent integer overflow (`size_t` since
                    // libexpat 2.11.0).
                    let name_len = name.len().saturating_add(1);
                    if name_len > usize::MAX - self.dtd.content_string_len {
                        return Err(XmlError::NoMemory.into());
                    }
                    self.dtd.content_string_len += name_len;
                    if let Some(sc) = self.dtd.scaffold.get_mut(myindex) {
                        sc.kind = ContentType::Name;
                        sc.quant = quant;
                        sc.name = Some(name);
                    }
                    hd = !self.handlers.element_decl;
                }
            }
            Role::GroupClose | Role::GroupCloseOpt | Role::GroupCloseRep | Role::GroupClosePlus => {
                if self.dtd.in_eldecl {
                    hd = !self.handlers.element_decl;
                    // libexpat master (D-075): no open group to close.
                    if self.dtd.scaff_level == 0 {
                        return Err(XmlError::Syntax.into());
                    }
                    self.dtd.scaff_level -= 1;
                    let idx = self
                        .dtd
                        .scaff_index
                        .get(self.dtd.scaff_level)
                        .copied()
                        .unwrap_or(0);
                    if let Some(sc) = self.dtd.scaffold.get_mut(idx) {
                        sc.quant = quant_of(role);
                    }
                    if self.dtd.scaff_level == 0 {
                        if self.handlers.element_decl && self.dtd.scaff_count > 0 {
                            // `build_model` allocates with the plain
                            // `malloc_fcn` (outside the tracker): the nodes
                            // and their names in one block.
                            let size = self
                                .dtd
                                .scaff_count
                                .saturating_mul(super::c_layout::XML_CONTENT)
                                .saturating_add(self.dtd.content_string_len);
                            if !self.tracker.t.content_model_malloc(size) {
                                return Err(XmlError::NoMemory.into());
                            }
                            let model = self.dtd.build_model()?;
                            self.ev_end(enc, Some(s));
                            let name = self.decl_element_name()?;
                            self.locate(h);
                            h.element_decl(&name, &model);
                        }
                        self.dtd.in_eldecl = false;
                        self.dtd.content_string_len = 0;
                    }
                }
            }
            Role::EntityNone => hd = !(self.dtd.keep_processing && self.handlers.entity_decl),
            Role::NotationNone => hd = !self.handlers.notation_decl,
            Role::AttlistNone => hd = !(self.dtd.keep_processing && self.handlers.attlist_decl),
            Role::ElementNone => hd = !self.handlers.element_decl,
            // Handled by `doProlog` itself (XML and text declarations,
            // instance start, PIs, comments, ignore sections, errors).
            Role::XmlDecl
            | Role::TextDecl
            | Role::InstanceStart
            | Role::Pi
            | Role::Comment
            | Role::None
            | Role::DoctypeNone
            | Role::Error
            | Role::IgnoreSect => {
                let _ = t;
                return Err(XmlError::UnexpectedState.into());
            }
        }
        Ok(hd)
    }

    /// `scaffold[scaffIndex[scaffLevel - 1]]`: the innermost open group.
    fn current_scaffold_group(&self) -> usize {
        self.dtd
            .scaff_level
            .checked_sub(1)
            .and_then(|l| self.dtd.scaff_index.get(l))
            .copied()
            .unwrap_or(0)
    }

    /// The external subset `#` handed to the external entity reference
    /// handler at the end of the doctype, or before the first element for
    /// a foreign DTD (`xmlparse.c` 5706-5742, 5762-5793; the caller checks
    /// that parameter entity parsing is on and a handler is set). With a
    /// foreign DTD the entity's base is the parser's base. After a read,
    /// the not-standalone handler decides.
    pub(crate) fn read_external_subset<H: Handler>(&mut self, h: &mut H) -> Result<(), Stop> {
        self.poll_base(h);
        let salt = self.salt;
        let direct = self.direct();
        let r = self
            .dtd
            .external_subset_entity(&salt, &mut self.tracker, direct)
            .map_err(|_| Stop::Error(XmlError::NoMemory))?;
        if self.use_foreign_dtd {
            let base = try_copy_opt(&self.cur_base)?;
            if let Some(e) = self.dtd.entity_mut(r) {
                e.base = base;
            }
        }
        if self.external_param_entity(h, r, false)? {
            self.check_not_standalone(h)?;
        }
        Ok(())
    }

    /// `XML_ROLE_PARAM_ENTITY_REF` / `XML_ROLE_INNER_PARAM_ENTITY_REF`.
    /// Returns C's `handleDefault`: whether the reference still goes to
    /// the default handler.
    fn param_entity_ref<E: Encoding, H: Handler>(
        &mut self,
        h: &mut H,
        enc: &E,
        buf: &[u8],
        role: Role,
        s: usize,
        next: usize,
    ) -> Result<bool, Stop> {
        self.dtd.has_param_entity_refs = true;
        if self.param_entity_parsing == ParamEntityParsing::Never {
            self.dtd.keep_processing = self.dtd.standalone;
            self.check_not_standalone(h)?;
            return Ok(true);
        }
        let name = Self::literal(enc, buf, s, next)?;
        // The name is stored in `dtd->pool` for the lookup.
        let direct = self.direct();
        self.tracker
            .store_text_discard(Pool::Dtd, &name, direct)
            .map_err(|_| Stop::Error(XmlError::NoMemory))?;
        let entity = self.dtd.param_entities.find(&self.salt, &name);
        // First, determine if a check for an existing declaration is
        // needed; if yes, check that the entity exists, and that it is
        // internal, otherwise call the skipped entity handler.
        let check = self.prolog_state.document_entity
            && if self.dtd.standalone {
                !self.in_internal_entity()
            } else {
                !self.dtd.has_param_entity_refs
            };
        let Some(id) = entity else {
            if check {
                return Err(XmlError::UndefinedEntity.into());
            }
            self.dtd.keep_processing = self.dtd.standalone;
            // Cannot report skipped entities in declarations.
            if role == Role::ParamEntityRef && self.handlers.skipped_entity {
                self.locate(h);
                h.skipped_entity(&name, true);
                return Ok(false);
            }
            return Ok(true);
        };
        let r = EntityRef::Param(id);
        let (open, has_text, is_internal) = match self.dtd.entity(r) {
            Some(e) => (e.open, e.text.is_some(), e.is_internal),
            None => (false, false, true),
        };
        if check && !is_internal {
            return Err(XmlError::EntityDeclaredInPe.into());
        }
        if open {
            return Err(XmlError::RecursiveEntityRef.into());
        }
        if has_text {
            self.open_param_entity(r, role == Role::ParamEntityRef)?;
            return Ok(false);
        }
        // An external parameter entity: only the external entity
        // reference handler can read it.
        if !self.handlers.external_entity_ref {
            self.dtd.keep_processing = self.dtd.standalone;
            return Ok(true);
        }
        if !self.external_param_entity(h, r, true)? {
            self.dtd.keep_processing = self.dtd.standalone;
            return Ok(false);
        }
        self.check_not_standalone(h)?;
        Ok(false)
    }

    /// `storeEntityValue` on `buf[ptr..]` (the slice ends at the end of the
    /// literal or replacement text), appending the replacement text to
    /// `out`. Returns at the end, or after opening a parameter entity
    /// (`*next_ptr` is then where to continue).
    #[allow(clippy::too_many_arguments)] // reason: mirrors the C signature of storeEntityValue plus the handler.
    pub(crate) fn store_entity_value<E: Encoding, H: Handler>(
        &mut self,
        h: &mut H,
        enc: &E,
        buf: &[u8],
        ptr: usize,
        out: &mut Vec<u8>,
        account: Account,
        next_ptr: &mut usize,
    ) -> Result<(), Stop> {
        let old_in_entity_value = self.prolog_state.in_entity_value;
        self.prolog_state.in_entity_value = true;
        let mut next = ptr;
        let r = self.store_entity_value_inner(h, enc, buf, ptr, out, account, &mut next);
        self.prolog_state.in_entity_value = old_in_entity_value;
        // If 'nextPtr' is given, it should be updated during the
        // processing.
        *next_ptr = next;
        r
    }

    #[allow(clippy::too_many_arguments)] // reason: mirrors the C signature of storeEntityValue plus the handler.
    fn store_entity_value_inner<E: Encoding, H: Handler>(
        &mut self,
        h: &mut H,
        enc: &E,
        buf: &[u8],
        ptr: usize,
        out: &mut Vec<u8>,
        account: Account,
        next_out: &mut usize,
    ) -> Result<(), Stop> {
        let m = E::MINBPC;
        let mut ptr = ptr;
        // C gives `dtd->entityValuePool` a block before anything else, so
        // that an empty value is not NULL (`xmlparse.c` 7126-7129; D-034
        // stage 4: the port grew it at the first character).
        {
            let direct = self.direct();
            let (p, mut heap) = self.tracker.pool(Pool::EntityValue, direct);
            p.ensure_block(&mut heap)
                .map_err(|_| Stop::Error(XmlError::NoMemory))?;
        }
        // Nothing to tokenize.
        if ptr >= buf.len() {
            return Ok(());
        }
        // How the previous token's characters reached the pool (see
        // `append_attribute_value`).
        let mut converted = false;
        loop {
            // `dtd->entityValuePool` grows with each token's characters.
            self.charge_current(Pool::EntityValue, out, converted)?;
            converted = false;
            let r = entity_value_tok(enc, buf, ptr);
            // XmlEntityValueTok doesn't always set the last arg.
            let mut next = r.next.unwrap_or(ptr);
            *next_out = next;
            if !self.diff_tolerated(r.scan, buf, ptr, next, account)
            {
                return Err(XmlError::AmplificationLimitBreach.into());
            }
            match r.scan {
                Scan::Token(Tok::ParamEntityRef) => {
                    if self.is_param_entity || enc.is_internal() {
                        let name = to_utf8(enc, bytes(buf, ptr + m, next - m))?;
                        // The name is stored in `m_tempPool` for the lookup.
                        let direct = self.direct();
                        self.tracker
                            .store_text_discard(Pool::Temp, &name, direct)
                            .map_err(|_| Stop::Error(XmlError::NoMemory))?;
                        let Some(id) = self.dtd.param_entities.find(&self.salt, &name) else {
                            // Not a well-formedness error - see XML 1.0:
                            // WFC Entity Declared (C cannot report a
                            // skipped entity here).
                            self.dtd.keep_processing = self.dtd.standalone;
                            return Ok(());
                        };
                        let r = EntityRef::Param(id);
                        let (open, external) = match self.dtd.entity(r) {
                            Some(e) => (e.open, e.system_id.is_some()),
                            None => (false, false),
                        };
                        if open || self.decl_entity == Some(r) {
                            self.ev_doc(enc, Some(ptr));
                            return Err(XmlError::RecursiveEntityRef.into());
                        }
                        if external {
                            // Read only by the external entity reference
                            // handler; without one it is skipped. Its
                            // parser appends to the value being built (C:
                            // the shared `dtd->entityValuePool`).
                            let read = if self.handlers.external_entity_ref {
                                self.pending_value = core::mem::take(out);
                                let read = self.external_param_entity(h, r, true);
                                *out = core::mem::take(&mut self.pending_value);
                                read?
                            } else {
                                false
                            };
                            if !read {
                                self.dtd.keep_processing = self.dtd.standalone;
                            }
                            ptr = next;
                            continue;
                        }
                        return self.process_entity(r, false, EntityType::Value);
                    }
                    // In the internal subset, PE references are not legal
                    // within markup declarations, e.g entity values in
                    // this case.
                    self.ev_doc(enc, Some(ptr));
                    return Err(XmlError::ParamEntityRef.into());
                }
                Scan::None => return Ok(()),
                Scan::Token(Tok::EntityRef | Tok::DataChars) => {
                    out.try_extend(&to_utf8(enc, bytes(buf, ptr, next))?)?;
                    converted = true;
                }
                Scan::TrailingCr | Scan::Token(Tok::DataNewline) => {
                    if r.scan == Scan::TrailingCr {
                        next = ptr + m;
                    }
                    out.try_push(0xA)?;
                }
                Scan::Token(Tok::CharRef) => {
                    let n = char_ref_number(enc, buf, ptr);
                    let Ok(c) = u32::try_from(n) else {
                        self.ev_doc(enc, Some(ptr));
                        return Err(XmlError::BadCharRef.into());
                    };
                    let mut tmp = [0u8; 4];
                    let k = utf8_encode(c, &mut tmp);
                    out.try_extend(tmp.get(..k).unwrap_or_default())?;
                }
                Scan::Partial => {
                    self.ev_doc(enc, Some(ptr));
                    return Err(XmlError::InvalidToken.into());
                }
                Scan::Invalid => {
                    self.ev_doc(enc, Some(next));
                    return Err(XmlError::InvalidToken.into());
                }
                _ => {
                    self.ev_doc(enc, Some(ptr));
                    return Err(XmlError::UnexpectedState.into());
                }
            }
            ptr = next;
        }
    }
}
