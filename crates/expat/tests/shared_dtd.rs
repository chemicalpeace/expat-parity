//! Parameter entity parsers share the document's DTD, including an element
//! declaration in progress (D-075, CVE-2026-154165, libexpat PR #1575).
//! An external entity parser that leaves that declaration changed makes
//! the reference fail, and `<!ELEMENT` does not nest.
//!
//! Uses only the public API.

use expat::{
    ContentModel, ErrorCode, Events, ExternalEntities, Handler, ParamEntityParsing, Parser,
};

const SALT: [u8; 16] = [9; 16];

/// The parse result and each element declaration's name and node count.
type Outcome = (Result<(), ErrorCode>, Vec<(Vec<u8>, usize)>);

/// Entity texts by system identifier, with whether each is fed as the
/// final piece; records every element declaration.
struct Resolver {
    entities: &'static [(&'static [u8], &'static [u8], bool)],
    decls: Vec<(Vec<u8>, usize)>,
}

impl Handler for Resolver {
    const EVENTS: Events = Events::NONE.element_decl(true).external_entity_ref(true);

    fn element_decl(&mut self, name: &[u8], model: &ContentModel) {
        self.decls.push((name.to_vec(), model.nodes.len()));
    }

    fn external_entity_ref(
        &mut self,
        entities: &mut ExternalEntities<'_>,
        context: Option<&[u8]>,
        _base: Option<&[u8]>,
        system_id: Option<&[u8]>,
        _public_id: Option<&[u8]>,
    ) -> bool {
        let Some(&(_, text, is_final)) = self.entities.iter().find(|e| Some(e.0) == system_id)
        else {
            return false;
        };
        let Some(mut child) = entities.create(context, None) else {
            return false;
        };
        child.parse_with(self, text, is_final).is_ok()
    }
}

fn run(entities: &'static [(&'static [u8], &'static [u8], bool)]) -> Outcome {
    let mut r = Resolver {
        entities,
        decls: Vec::new(),
    };
    let mut p = Parser::new(SALT);
    p.set_param_entity_parsing(ParamEntityParsing::Always);
    let res = p
        .parse_with(&mut r, b"<!DOCTYPE doc SYSTEM 'one'>\n<doc/>", true)
        .map_err(|e| e.code());
    (res, r.decls)
}

/// `test_misc_shared_dtd_robustness_linear`: the inner entity starts an
/// element declaration inside the outer one and is left unfinished. In
/// libexpat 2.11.0 this writes before the scaffold index; the port used
/// to report a model without nodes.
#[test]
fn nested_element_declaration_from_a_parameter_entity_fails() {
    let (res, decls) = run(&[
        (
            b"one",
            b"<!ENTITY % pe SYSTEM 'two'>\n<!ELEMENT a ((b %pe; ))>\n",
            true,
        ),
        (b"two", b"<!ELEMENT x ", false),
    ]);
    assert_eq!(res, Err(ErrorCode::ExternalEntityHandling));
    assert!(decls.is_empty(), "{decls:?}");
}

/// The same, with the inner declaration complete.
#[test]
fn complete_nested_element_declaration_fails() {
    let (res, decls) = run(&[
        (
            b"one",
            b"<!ENTITY % pe SYSTEM 'two'>\n<!ELEMENT e (%pe; a)>\n",
            true,
        ),
        (b"two", b"<!ELEMENT x (b,c)>\n", true),
    ]);
    assert_eq!(res, Err(ErrorCode::ExternalEntityHandling));
    assert!(decls.is_empty(), "{decls:?}");
}

/// Element declarations in an external parameter entity referenced
/// between declarations are still accepted.
#[test]
fn declarations_from_a_parameter_entity_are_accepted() {
    let (res, decls) = run(&[
        (
            b"one",
            b"<!ENTITY % pe SYSTEM 'two'>\n<!ELEMENT a (b)>\n%pe;\n<!ELEMENT c (d)*>\n",
            true,
        ),
        (b"two", b"<!ELEMENT x (y|(z,w))>\n", true),
    ]);
    assert_eq!(res, Ok(()));
    assert_eq!(
        decls,
        [(b"a".to_vec(), 2), (b"x".to_vec(), 5), (b"c".to_vec(), 2)]
    );
}
