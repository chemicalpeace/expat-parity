//! Raw declarations of `shim/oracle.h`. Keep in sync with that header.

use std::ffi::{c_char, c_int, c_longlong, c_uint, c_ulonglong, c_ushort, c_void};

/// Mirror of `struct oracle_tracker_event`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct OracleTrackerEvent {
    pub(crate) size: c_ulonglong,
    pub(crate) total: c_ulonglong,
    pub(crate) peak: c_ulonglong,
    pub(crate) direct: c_ulonglong,
    pub(crate) line: c_int,
    pub(crate) op: c_char,
    pub(crate) refused: c_char,
}

/// Mirror of `struct oracle_options`.
#[repr(C)]
pub(crate) struct OracleOptions {
    pub(crate) encoding: *const c_char,
    pub(crate) ns_separator: c_int,
    pub(crate) chunk_size: usize,
    pub(crate) param_entity_parsing: c_int,
    pub(crate) buffer_api: c_int,
    pub(crate) no_reparse_deferral: c_int,
    pub(crate) ns_triplets: c_int,
    pub(crate) set_bl_amplification: c_int,
    pub(crate) bl_amplification: f32,
    pub(crate) set_bl_threshold: c_int,
    pub(crate) bl_threshold: u64,
    pub(crate) set_at_amplification: c_int,
    pub(crate) at_amplification: f32,
    pub(crate) set_at_threshold: c_int,
    pub(crate) at_threshold: u64,
    pub(crate) text_digest: c_int,
    pub(crate) trace_accounting: c_int,
    pub(crate) heap_cap: usize,
    pub(crate) fail_allocs: c_int,
    pub(crate) fail_alloc_after: u64,
    pub(crate) ext_handler: c_int,
    pub(crate) not_standalone: c_int,
    pub(crate) use_foreign_dtd: c_int,
    pub(crate) unparsed_handler: c_int,
    pub(crate) ext_data: *const u8,
    pub(crate) ext_len: usize,
    pub(crate) ext_encoding: *const c_char,
    pub(crate) handler_mask_set: c_int,
    pub(crate) handler_mask: std::os::raw::c_uint,
}

/// Mirror of `struct oracle_role_state`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OracleRoleState {
    pub(crate) handler: c_int,
    pub(crate) level: c_uint,
    pub(crate) role_none: c_int,
    pub(crate) include_level: c_uint,
    pub(crate) document_entity: c_int,
}

unsafe extern "C" {
    pub(crate) fn oracle_type_table(id: c_int, out: *mut u8) -> c_int;
    pub(crate) fn oracle_ucs2_naming(which: c_int, hi: c_uint, lo: c_uint) -> c_int;
    pub(crate) fn oracle_utf8_predicate(pred: c_int, p: *const u8, len: usize) -> c_int;
    pub(crate) fn oracle_utf16_pair_naming(big: c_int, which: c_int, p: *const u8) -> c_int;
    pub(crate) fn oracle_utf8_encode(c: c_int, out: *mut u8) -> c_int;
    pub(crate) fn oracle_utf16_encode(c: c_int, out: *mut c_ushort) -> c_int;
    pub(crate) fn oracle_siphash24(
        key: *const u8,
        data: *const u8,
        len: usize,
        split: usize,
    ) -> u64;
    pub(crate) fn oracle_sip24_valid() -> c_int;
    pub(crate) fn oracle_tok_scan(
        enc: *const c_void,
        which: c_int,
        buf: *const u8,
        len: usize,
        ptr: usize,
        next: *mut c_longlong,
    ) -> c_int;
    pub(crate) fn oracle_tok_is_public_id(
        enc: *const c_void,
        buf: *const u8,
        len: usize,
        ptr: usize,
        bad: *mut c_longlong,
    ) -> c_int;
    pub(crate) fn oracle_tok_get_atts(
        enc: *const c_void,
        buf: *const u8,
        ptr: usize,
        atts_max: c_int,
        out: *mut c_longlong,
    ) -> c_int;
    pub(crate) fn oracle_tok_char_ref_number(
        enc: *const c_void,
        buf: *const u8,
        ptr: usize,
    ) -> c_int;
    pub(crate) fn oracle_tok_predefined_entity_name(
        enc: *const c_void,
        buf: *const u8,
        len: usize,
        ptr: usize,
    ) -> c_int;
    pub(crate) fn oracle_tok_name_matches_ascii(
        enc: *const c_void,
        buf: *const u8,
        len: usize,
        ptr: usize,
        ascii: *const c_char,
    ) -> c_int;
    pub(crate) fn oracle_tok_name_length(
        enc: *const c_void,
        buf: *const u8,
        ptr: usize,
    ) -> c_longlong;
    pub(crate) fn oracle_tok_skip_s(enc: *const c_void, buf: *const u8, ptr: usize) -> c_longlong;
    pub(crate) fn oracle_tok_update_position(
        enc: *const c_void,
        buf: *const u8,
        len: usize,
        ptr: usize,
        pos: *mut c_ulonglong,
    );
    pub(crate) fn oracle_encoding(id: c_int) -> *const c_void;
    pub(crate) fn oracle_convert(
        enc: *const c_void,
        to_utf16: c_int,
        from: *const u8,
        from_len: usize,
        to: *mut c_void,
        to_len: usize,
        read: *mut usize,
        written: *mut usize,
    ) -> c_int;
    pub(crate) fn oracle_trim_utf8(from: *const u8, len: usize) -> usize;
    pub(crate) fn oracle_unknown_new(
        map: *const c_int,
        tab: *const c_int,
        ns: c_int,
    ) -> *mut c_void;
    pub(crate) fn oracle_unknown_enc(h: *const c_void) -> *const c_void;
    pub(crate) fn oracle_unknown_free(h: *mut c_void);
    pub(crate) fn oracle_init_scan(
        name: *const c_char,
        ns: c_int,
        state: c_int,
        buf: *const u8,
        len: usize,
        ptr: usize,
        next: *mut c_longlong,
        selected: *mut c_int,
    ) -> c_int;
    pub(crate) fn oracle_init_update_position(
        buf: *const u8,
        len: usize,
        ptr: usize,
        pos: *mut c_ulonglong,
    );
    pub(crate) fn oracle_parse_xml_decl(
        ns: c_int,
        is_general_text_entity: c_int,
        enc: *const c_void,
        buf: *const u8,
        ptr: usize,
        end: usize,
        out: *mut c_longlong,
        standalone: *mut c_int,
    ) -> c_int;
    pub(crate) fn oracle_role_run(
        external: c_int,
        init: *const OracleRoleState,
        enc: *const c_void,
        buf: *const u8,
        n: usize,
        toks: *const c_int,
        ptrs: *const usize,
        ends: *const usize,
        roles: *mut c_int,
        states: *mut OracleRoleState,
    ) -> c_int;
    pub(crate) fn oracle_parse_trace(
        doc: *const u8,
        len: usize,
        opts: *const OracleOptions,
        out: *mut *mut u8,
        out_len: *mut usize,
    ) -> c_int;
    pub(crate) fn oracle_last_heap_peak() -> usize;
    pub(crate) fn oracle_last_tracker(created: *mut u64, end: *mut u64);
    pub(crate) fn oracle_c_sizes(out: *mut usize, n: usize) -> usize;
    pub(crate) fn oracle_c_compiler() -> *const core::ffi::c_char;
    pub(crate) fn oracle_tracker_events_capture(on: c_int);
    pub(crate) fn oracle_tracker_events_take(
        out: *mut *mut OracleTrackerEvent,
        complete: *mut c_int,
        at_end: *mut usize,
    ) -> usize;
    pub(crate) fn oracle_free(p: *mut c_void);
    pub(crate) fn oracle_core_run(
        prog: *const u8,
        len: usize,
        out: *mut *mut u8,
        out_len: *mut usize,
    ) -> c_int;
    pub(crate) fn oracle_pool_bytes_to_allocate_for(block_size: usize) -> usize;
    pub(crate) fn oracle_buffer_run(
        doc: *const u8,
        len: usize,
        ops: *const c_int,
        nops: usize,
        encoding: *const c_char,
        ns: c_int,
        ns_sep: c_int,
        deferral: c_int,
        error_positions: c_int,
        out: *mut *mut u8,
        out_len: *mut usize,
    ) -> c_int;
    pub(crate) fn oracle_block_header_size() -> usize;
    pub(crate) fn oracle_parser_hash(
        salt: *const u8,
        key: *const c_char,
        len: usize,
        ulong_bits: *mut c_int,
    ) -> c_ulonglong;
    pub(crate) fn oracle_expat_version() -> *const c_char;
    pub(crate) fn oracle_error_string(code: c_int) -> *const c_char;
}
