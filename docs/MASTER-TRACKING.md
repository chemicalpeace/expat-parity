# libexpat master after 2.11.0

Changes to `expat/lib` on libexpat's development branch since `R_2_11_0`
(2026-11-23), and where the port stands on each. The aim is that the port
of the next libexpat release (2.12.0) is a small step: behaviour changes
are ported here ahead of the release, each with its decision entry, and
the C comparisons switch to the release when it is tagged.

Reviewed up to master `f84d8f16` (2026-12-21), plus #1623 (2026-12-24).
libexpat 2.12.0 is planned for January 2027 (libexpat issue #1618).

Status: **ported** (on `main`), **pending** (to port), **n/a** (no
counterpart in the port: refactoring, comments, C-only build or platform
details).

## Security fixes

| Commit(s) | Change | Status |
| --- | --- | --- |
| c0bb7020, 324b19d9, 3aee17c3, 0bdbc308, 75e4d865, 03bc42aa | Shared DTD scaffold across parameter entity parsers (CVE-2026-154165) | ported (D-075) |
| 20937920 | `XML_ERROR_NOT_SAFE_TO_START`; no two parsers parse into one shared DTD | ported for the C interface (D-075) |
| 898e041c | `in_eldecl` set without an element declaration handler | pending (changes allocation counts) |
| 8c34d959 | Per-tag scan over valueless default attributes (CVE-2026-141595) | ported (D-076); tracker counts pending |
| c30aaa27, 71c72679, e5ba0c51 | Suspension inside an entity's CDATA section (CVE-2026-141596) | ported (D-077) |

## Behaviour changes

| Commit(s) | Change | Status |
| --- | --- | --- |
| 43753318 | Incomplete trailing whitespace character rejected in `epilogProcessor` | pending |
| 26d9e1f0 | `]]]>` closes an IGNORE section | pending |
| 09e8e609 | Partial character recognition in `contentTok` | pending |
| e54f3b23 | Suspension from within an XML declaration handler | pending |
| accaab52 | Duplicate detection in attribute-list declarations | pending |
| d3f882d6 | Tag closing level comparison | pending |
| 1ef196b4 | Hash salt refused after parsing has started | pending |
| 747f052f, be4e19b0, d6492919 | `XML_SetHashSalt(0)` after a non-zero salt | pending |
| d900c1b3, 995be5c4, a8bde070, c76d2e86, db1c5f16, 1923f564, a48e7395, 9744d5a8 | Subparser registration; `XML_ParserReset` and `XML_ParserFree` refused on a parent with live subparsers | pending (C interface) |
| cf702bd1, 5ebca47c, 9c315fc0, 9f78c42b, 64ab6bdd, 7d19adc1, 8e4c46fd | Out-of-memory cleanup in `getAttributeId` and `setElementTypePrefix` | pending (allocation tracker) |
| c9087a07, e1759e34, e06b823b, f19730c2 | `trimToCompleteUtf8Characters` and malformed UTF-8 | pending (check) |
| 3352ed9c, efa87103 (#1612) | CR and CR LF in system identifiers become LF (doctype, entity, parameter entity, notation, unparsed entity); the external entity handler sees the normalized form. C normalizes in place after the pool store, so pool sizes are those of the raw literal | pending |
| 48aca561, d4aa1e5a (#1613) | With namespace processing, the local part of a prefixed DTD name must start with a name start character (`p:-x`, `p:.x`, `p:1x` rejected); Nmtoken enumerations such as `(a:1\|b)` are unchanged. A non-start multibyte character after the colon gives `XML_ERROR_INVALID_TOKEN`, an ASCII one `XML_ERROR_SYNTAX` | pending |
| 8d073ab0, c4236cd2 (#1623, merge 13360303, 2026-12-24) | `XML_StopParser(parser, XML_TRUE)` called from outside a handler fails with `XML_ERROR_NOT_STARTED` instead of suspending; stopping with `resumable = XML_FALSE` is unchanged | pending (2.12.0) |

## No counterpart

| Commit(s) | Change |
| --- | --- |
| 37ab297f, 307189a1 | `/dev/urandom` short reads (the port takes entropy from the caller or `getrandom`) |
| caa656b1 | `XML_GE == 0` with `XML_UNICODE` |
| a49fdca3, caed864c, a1326ac5 | Dead guards and compiler warnings |
| 8ff9a303, e6883dd8 | Header and testing build details |
| cd97b390, 7ddf8b03, 3b903282, 37faaa09, 3b0162db | Refactoring and comments |
| 2baa0cde, 4138b081 | `m_ns` as `bool`, passed to the scanner functions (refactoring for 48aca561) |
| c409c729, afb5b391, b7172213, 1af6e43b, 895c54c3, a31a68f3, c2aa9778, 1044df00, 338fd267, 6eb88560, f5719c09 (#1604) | `xmlwf` copy mode with external entities (the port has no `xmlwf`) |
| 1040a2a5, fe4555fd (#1608) | `xml_lpm_fuzzer` content model walk |
| 18457d26, 9ec448ff (#1610) | README list of unsupported environments |
| 75a1ba59, 177abc9e | Documentation in `expat.h` |

## Open upstream pull requests to watch

| PR | Change | Note |
| --- | --- | --- |
| #1609 | External parameter entities in entity values: `entityValueProcessor` uses `XmlEntityValueTok`, `entityValueTok` checks multibyte sequences, `XML_TOK_PARTIAL_CHAR` handled in `storeEntityValue` (fixes #1577) | open, 11 commits as of 2026-12-24. Touches the same code as D-075; pending for the 2.12.0 port, ported once merged |
| #1606 | `callStoreEntityValue` in the entity value processors | merged (e630fc57), not yet reviewed here |
