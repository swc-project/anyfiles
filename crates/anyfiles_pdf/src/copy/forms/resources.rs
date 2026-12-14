//! The form defaults: `/DA`, `/Q`, `/DR`, and `/NeedAppearances` (§5 "Form
//! fields" in the design).
//!
//! - The output form takes `/DA` and `/Q` from the base document when it
//!   has a form, and else from the first source in output order with
//!   copied fields. A copied top-level field without its own `/DA` or `/Q`
//!   gets the value of its source's form when that value differs from the
//!   output value (a missing `/Q` is 0).
//! - The `/DR` resources of the base form and of each source with copied
//!   fields, in that order, are merged by name, category by category
//!   (`/Font`, `/XObject`, `/Encoding`, ...). A name that the output has for
//!   the same resource is shared; a name that it has for a different
//!   resource gets a new name, `_2` or the next free number. Two resources
//!   are the same when they are the same object of one source, or when
//!   their objects are equal, entry by entry (a check with a limit on its
//!   work). A category that is not a dictionary keeps its first value.
//! - The font names of the `/DA` strings of the fields and annotations of a
//!   source change with its renamed fonts: the name before the size and
//!   `Tf`. FreeText annotations change too, because their `/DA` uses the
//!   fonts of the form.
//! - `/NeedAppearances` is true when a source with copied fields has it;
//!   otherwise the output keeps the value of the base form.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

use super::super::Copier;
use super::super::names::suffixed;
use super::Form;
use crate::error::Result;
use crate::tree::{get, resolve};

/// The form defaults of an output.
#[derive(Default)]
pub(super) struct Defaults {
    /// The entries of the output form: `/DA`, `/Q`, `/DR`, and
    /// `/NeedAppearances`.
    pub(super) entries: Vec<(&'static [u8], Object)>,
    /// For each source, the `/DA` and `/Q` that its top-level fields
    /// without their own get.
    pub(super) fields: Vec<Vec<(&'static [u8], Object)>>,
}

/// A resource of a `/DR` dictionary: its category and its name.
type ResourceKey = (Vec<u8>, Vec<u8>);

/// The largest number of object pairs that [`same_object`] compares.
const COMPARE_LIMIT: usize = 4096;

impl Copier<'_, '_> {
    /// Computes the form defaults of the output, and the font renames of
    /// each source ([`Copier::font_renames`]).
    pub(super) fn form_defaults(&mut self, form: &Form<'_, '_>) -> Result<Defaults> {
        let source_count = self.sources.len();
        // The first scope of each source with copied fields, in output
        // order.
        let mut with_fields: Vec<usize> = Vec::new();
        let mut seen = HashSet::new();
        for &field in &form.top {
            let scope = form.instances[form.fields[field].instance].scope;
            if seen.insert(self.scopes[scope].source) {
                with_fields.push(scope);
            }
        }
        let base_form = self
            .base
            .filter(|&scope| self.source(scope).fields.form.is_some());
        // The scopes whose forms make the output form: the base document,
        // then the sources with copied fields.
        let mut order: Vec<usize> = base_form.into_iter().collect();
        let base_source = base_form.map(|scope| self.scopes[scope].source);
        order.extend(
            with_fields
                .iter()
                .filter(|&&scope| Some(self.scopes[scope].source) != base_source),
        );

        let mut defaults = Defaults {
            entries: Vec::new(),
            fields: vec![Vec::new(); source_count],
        };
        let resources = self.merge_resources(&order)?;

        // `/DA` and `/Q` of the output.
        let form_scope = base_form.or_else(|| with_fields.first().copied());
        let value = |copier: &Self, scope: usize, key: &[u8]| -> Option<Object> {
            let source = copier.source(scope);
            let (_, dict) = source.fields.form?;
            match (key, get(source.doc, dict, key)?) {
                (b"DA", Object::String(da, format)) => {
                    let renames = &copier.font_renames[copier.scopes[scope].source];
                    let da = rename_fonts(da, renames).unwrap_or_else(|| da.clone());
                    Some(Object::String(da, *format))
                }
                (b"Q", Object::Integer(q)) => Some(Object::Integer(*q)),
                _ => None,
            }
        };
        let output_da = form_scope.and_then(|scope| value(self, scope, b"DA"));
        let output_q = form_scope.and_then(|scope| value(self, scope, b"Q"));
        for &scope in &with_fields {
            let source = self.scopes[scope].source;
            let da = value(self, scope, b"DA");
            if let Some(da) = da
                && !same_string(Some(&da), output_da.as_ref())
            {
                defaults.fields[source].push((b"DA", da));
            }
            let q = value(self, scope, b"Q").unwrap_or(Object::Integer(0));
            if q != output_q.clone().unwrap_or(Object::Integer(0)) {
                defaults.fields[source].push((b"Q", q));
            }
        }
        if let Some(da) = output_da {
            defaults.entries.push((b"DA", da));
        }
        if let Some(q) = output_q {
            defaults.entries.push((b"Q", q));
        }
        if !resources.is_empty() {
            defaults
                .entries
                .push((b"DR", Object::Dictionary(resources)));
        }

        // `/NeedAppearances`.
        let need = |scope: usize| -> Option<bool> {
            let source = self.source(scope);
            let (_, dict) = source.fields.form?;
            match get(source.doc, dict, b"NeedAppearances") {
                Some(Object::Boolean(need)) => Some(*need),
                _ => None,
            }
        };
        let need_appearances = if with_fields.iter().any(|&scope| need(scope) == Some(true)) {
            Some(true)
        } else {
            base_form.and_then(need)
        };
        if let Some(need) = need_appearances {
            defaults
                .entries
                .push((b"NeedAppearances", Object::Boolean(need)));
        }
        Ok(defaults)
    }

    /// Merges the `/DR` dictionaries of the forms of `scopes`, in order,
    /// and records the renamed fonts of each source.
    fn merge_resources(&mut self, scopes: &[usize]) -> Result<Dictionary> {
        let mut out = Dictionary::new();
        // The source and the source object of each resource of the output,
        // by category and name.
        let mut origins: HashMap<ResourceKey, (usize, &Object)> = HashMap::new();
        for &scope in scopes {
            let source_index = self.scopes[scope].source;
            let source = self.source(scope);
            let doc = source.doc;
            let Some(Object::Dictionary(resources)) = source
                .fields
                .form
                .and_then(|(_, form)| get(doc, form, b"DR"))
            else {
                continue;
            };
            for (category, value) in resources {
                let Object::Dictionary(entries) = resolve(doc, value).1 else {
                    if !out.has(category) {
                        let mut value = value.clone();
                        self.transform(&mut value, scope, None)?;
                        out.set(category.clone(), value);
                    }
                    continue;
                };
                let own: HashSet<&Vec<u8>> = entries.iter().map(|(name, _)| name).collect();
                for (name, resource) in entries {
                    let key = (category.clone(), name.clone());
                    let mut new_name = name.clone();
                    if let Some(&(other, original)) = origins.get(&key) {
                        let other_doc = self.sources[other].doc;
                        if same_object(other_doc, original, doc, resource) {
                            continue;
                        }
                        let taken = |name: &Vec<u8>| {
                            origins.contains_key(&(category.clone(), name.clone()))
                                || own.contains(name)
                        };
                        new_name = (2..)
                            .map(|n| suffixed(name, n))
                            .find(|name| !taken(name))
                            .unwrap_or_default();
                        if category == b"Font" {
                            self.font_renames[source_index].insert(name.clone(), new_name.clone());
                        }
                    }
                    origins.insert(
                        (category.clone(), new_name.clone()),
                        (source_index, resource),
                    );
                    let mut value = resource.clone();
                    self.transform(&mut value, scope, None)?;
                    match out.get_mut(category) {
                        Ok(Object::Dictionary(dict)) => dict.set(new_name, value),
                        _ => {
                            let mut dict = Dictionary::new();
                            dict.set(new_name, value);
                            out.set(category.clone(), dict);
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

/// true when two optional strings have the same bytes.
fn same_string(a: Option<&Object>, b: Option<&Object>) -> bool {
    match (a, b) {
        (Some(Object::String(a, _)), Some(Object::String(b, _))) => a == b,
        (None, None) => true,
        _ => false,
    }
}

/// Changes the font name of the `/DA` string of `dict` (resolved in
/// `doc`) as `renames` says.
pub(crate) fn rename_da(
    dict: &mut Dictionary,
    doc: &Document,
    renames: &HashMap<Vec<u8>, Vec<u8>>,
) {
    if renames.is_empty() {
        return;
    }
    let Some(Object::String(da, format)) = get(doc, dict, b"DA") else {
        return;
    };
    if let Some(da) = rename_fonts(da, renames) {
        let format: StringFormat = *format;
        dict.set("DA", Object::String(da, format));
    }
}

/// true when `a` in `a_doc` and `b` in `b_doc` are equal objects: the same
/// object of one document, or objects with equal entries and items, also
/// through references. The check compares at most [`COMPARE_LIMIT`] pairs
/// of objects; larger objects are not equal. It counts a pair when it
/// queues it, so a wide array or dictionary does not queue more pairs than
/// the limit allows.
pub(super) fn same_object(a_doc: &Document, a: &Object, b_doc: &Document, b: &Object) -> bool {
    let one_doc = std::ptr::eq(a_doc, b_doc);
    let mut seen: HashSet<(ObjectId, ObjectId)> = HashSet::new();
    let mut stack = vec![(a, b)];
    // The pairs that the stack can still take, after the first pair.
    let mut budget = COMPARE_LIMIT - 1;
    while let Some((a, b)) = stack.pop() {
        debug_assert!(stack.len() < COMPARE_LIMIT);
        let (a_id, a) = resolve(a_doc, a);
        let (b_id, b) = resolve(b_doc, b);
        if let (Some(a_id), Some(b_id)) = (a_id, b_id)
            && ((one_doc && a_id == b_id) || !seen.insert((a_id, b_id)))
        {
            // A pair that is being compared is equal unless another pair
            // differs.
            continue;
        }
        match (a, b) {
            (Object::Array(a), Object::Array(b)) => {
                if a.len() != b.len() || a.len() > budget {
                    return false;
                }
                budget -= a.len();
                stack.extend(a.iter().zip(b));
            }
            (Object::Dictionary(a), Object::Dictionary(b)) => {
                if !push_entries(a, b, &mut stack, &mut budget) {
                    return false;
                }
            }
            (Object::Stream(a), Object::Stream(b)) => {
                if a.content != b.content
                    || !push_entries(&a.dict, &b.dict, &mut stack, &mut budget)
                {
                    return false;
                }
            }
            (a, b) => {
                if a != b {
                    return false;
                }
            }
        }
    }
    true
}

/// Pushes the pairs of entries of two dictionaries with the same keys
/// (without `/Length`), or returns false when the keys differ or the pairs
/// are more than `budget`. `budget` counts the pairs that can still be
/// pushed.
fn push_entries<'o>(
    a: &'o Dictionary,
    b: &'o Dictionary,
    stack: &mut Vec<(&'o Object, &'o Object)>,
    budget: &mut usize,
) -> bool {
    let keys = |dict: &'o Dictionary| dict.iter().filter(|(key, _)| key.as_slice() != b"Length");
    // `len` and `has` do not walk the entries, so a wide dictionary is not
    // walked when it is over the budget.
    let entries = |dict: &Dictionary| dict.len() - usize::from(dict.has(b"Length"));
    let count = entries(a);
    if count != entries(b) || count > *budget {
        return false;
    }
    *budget -= count;
    for (key, value) in keys(a) {
        let Ok(other) = b.get(key) else {
            return false;
        };
        stack.push((value, other));
    }
    true
}

/// A token of a content stream: its byte range and kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Name(usize, usize),
    Regular(usize, usize),
    Other,
}

fn is_white(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// The tokens of a content stream, such as a `/DA` string.
fn tokenize(data: &[u8]) -> Vec<Token> {
    let at = |index: usize| data.get(index).copied();
    let regular_end = |mut index: usize| {
        while at(index).is_some_and(|byte| !is_white(byte) && !is_delimiter(byte)) {
            index += 1;
        }
        index
    };
    let mut tokens = Vec::new();
    let mut index = 0;
    while let Some(byte) = at(index) {
        match byte {
            _ if is_white(byte) => index += 1,
            b'%' => {
                while at(index).is_some_and(|byte| byte != b'\n' && byte != b'\r') {
                    index += 1;
                }
            }
            b'/' => {
                let end = regular_end(index + 1);
                tokens.push(Token::Name(index, end));
                index = end;
            }
            b'(' => {
                // A literal string, with nested parentheses and escapes.
                let mut depth = 0usize;
                while let Some(byte) = at(index) {
                    index += 1;
                    match byte {
                        b'\\' => index += 1,
                        b'(' => depth += 1,
                        b')' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                tokens.push(Token::Other);
            }
            b'<' if at(index + 1) == Some(b'<') => {
                index += 2;
                tokens.push(Token::Other);
            }
            b'<' => {
                while at(index).is_some_and(|byte| byte != b'>') {
                    index += 1;
                }
                index += 1;
                tokens.push(Token::Other);
            }
            _ if is_delimiter(byte) => {
                index += 1;
                tokens.push(Token::Other);
            }
            _ => {
                let end = regular_end(index);
                tokens.push(Token::Regular(index, end));
                index = end;
            }
        }
    }
    tokens
}

/// The bytes of a name token without `/`, with `#xx` escapes decoded.
fn decode_name(token: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(token.len());
    let mut index = 0;
    while let Some(&byte) = token.get(index) {
        let hex = token
            .get(index + 1..index + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (byte, hex) {
            (b'#', Some(decoded)) => {
                out.push(decoded);
                index += 3;
            }
            _ => {
                out.push(byte);
                index += 1;
            }
        }
    }
    out
}

/// A name token for `name`, with `#xx` escapes where needed.
fn encode_name(name: &[u8]) -> Vec<u8> {
    let mut out = vec![b'/'];
    for &byte in name {
        if (0x21..=0x7E).contains(&byte) && byte != b'#' && !is_delimiter(byte) {
            out.push(byte);
        } else {
            out.extend(format!("#{byte:02X}").bytes());
        }
    }
    out
}

/// Changes the font name of each `Tf` operator of a `/DA` string (the
/// name before the size and `Tf`) as `renames` says. Returns `None` when
/// nothing changes.
pub(super) fn rename_fonts(da: &[u8], renames: &HashMap<Vec<u8>, Vec<u8>>) -> Option<Vec<u8>> {
    if renames.is_empty() {
        return None;
    }
    let tokens = tokenize(da);
    let mut edits = Vec::new();
    for window in tokens.windows(3) {
        let [
            Token::Name(start, end),
            Token::Regular(size, size_end),
            Token::Regular(op, op_end),
        ] = *window
        else {
            continue;
        };
        let number = da.get(size..size_end).is_some_and(|size| {
            !size.is_empty()
                && size
                    .iter()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.'))
        });
        if !number || da.get(op..op_end) != Some(b"Tf".as_slice()) {
            continue;
        }
        let name = decode_name(da.get(start + 1..end).unwrap_or_default());
        if let Some(new) = renames.get(&name) {
            edits.push((start, end, encode_name(new)));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(da.len() + 8);
    let mut last = 0;
    for (start, end, name) in edits {
        out.extend_from_slice(da.get(last..start).unwrap_or_default());
        out.extend(name);
        last = end;
    }
    out.extend_from_slice(da.get(last..).unwrap_or_default());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::load;
    use crate::test_pdf::PdfBuilder;

    fn renames(pairs: &[(&str, &str)]) -> HashMap<Vec<u8>, Vec<u8>> {
        pairs
            .iter()
            .map(|(a, b)| (a.as_bytes().to_vec(), b.as_bytes().to_vec()))
            .collect()
    }

    #[test]
    fn renames_the_fonts_of_da_strings() {
        let map = renames(&[("Helv", "Helv_2"), ("F 1", "F#2")]);
        let rename =
            |da: &str| rename_fonts(da.as_bytes(), &map).map(|da| String::from_utf8(da).unwrap());
        assert_eq!(
            rename("/Helv 12 Tf 0 g").as_deref(),
            Some("/Helv_2 12 Tf 0 g")
        );
        assert_eq!(
            rename("0 g /Helv 0 Tf").as_deref(),
            Some("0 g /Helv_2 0 Tf")
        );
        assert_eq!(
            rename("/Helv\n9.5\rTf").as_deref(),
            Some("/Helv_2\n9.5\rTf")
        );
        // Escapes in names, both ways.
        assert_eq!(rename("/F#201 10 Tf").as_deref(), Some("/F#232 10 Tf"));
        // Only the operand of `Tf` changes.
        assert_eq!(rename("/Helv cs 1 0 0 scn"), None);
        assert_eq!(rename("(/Helv 12 Tf) Tj /Cour 12 Tf"), None);
        assert_eq!(rename("/Cour 12 Tf"), None);
        assert_eq!(rename("% /Helv 12 Tf\n/Cour 12 Tf"), None);
        assert_eq!(
            rename("<</Helv 1>> /Helv 1 Tf").as_deref(),
            Some("<</Helv 1>> /Helv_2 1 Tf")
        );
        // Damaged strings do not fail.
        assert_eq!(rename("(unclosed /Helv 12 Tf"), None);
        assert_eq!(rename("/"), None);
        assert_eq!(rename("<abc"), None);
        assert_eq!(rename_fonts(b"/Helv 1 Tf", &HashMap::new()), None);
    }

    #[test]
    fn compares_objects() {
        let make = |font: &str| {
            PdfBuilder::new("1.7")
                .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
                .object(2, "<< /Type /Pages /Kids [] /Count 0 >>")
                .object(3, font)
                .object(
                    4,
                    "<< /Type /Encoding /Differences [1 /a 2 /b] /Self 4 0 R >>",
                )
                .stream(5, "/Filter /None", b"data")
                .build("/Root 1 0 R")
        };
        let a = load(
            &make("<< /Type /Font /BaseFont /Helvetica /Encoding 4 0 R >>"),
            None,
        )
        .unwrap();
        let b = load(
            &make("<< /BaseFont /Helvetica /Type /Font /Encoding 4 0 R >>"),
            None,
        )
        .unwrap();
        let c = load(
            &make("<< /Type /Font /BaseFont /Courier /Encoding 4 0 R >>"),
            None,
        )
        .unwrap();
        let (a, b, c) = (&a.document, &b.document, &c.document);
        let font = Object::Reference((3, 0));
        assert!(same_object(a, &font, b, &font));
        assert!(!same_object(a, &font, c, &font));
        assert!(same_object(a, &font, a, &font));
        let stream = Object::Reference((5, 0));
        assert!(same_object(a, &stream, b, &stream));
        assert!(!same_object(a, &stream, b, &font));
        assert!(!same_object(a, &Object::Integer(1), b, &Object::Real(1.0)));
    }

    #[test]
    fn compares_at_most_the_limit_of_pairs() {
        let (a_doc, b_doc) = (Document::new(), Document::new());
        let array = |len: usize| Object::Array((0..len as i64).map(Object::Integer).collect());
        let dictionary = |len: usize| {
            let mut dict = Dictionary::new();
            for n in 0..len {
                dict.set(format!("K{n}"), Object::Integer(n as i64));
            }
            Object::Dictionary(dict)
        };
        let stream = |len: usize| {
            let Object::Dictionary(mut dict) = dictionary(len) else {
                unreachable!()
            };
            // The `/Length` entry is not compared, and not counted.
            dict.set("Length", Object::Integer(len as i64));
            Object::Stream(lopdf::Stream::new(dict, b"data".to_vec()))
        };
        let makers: [&dyn Fn(usize) -> Object; 3] = [&array, &dictionary, &stream];
        for make in makers {
            // The first pair and one pair for each item or entry.
            let fits = COMPARE_LIMIT - 1;
            assert!(same_object(&a_doc, &make(fits), &b_doc, &make(fits)));
            assert!(same_object(&a_doc, &make(0), &b_doc, &make(0)));
            let over = fits + 1;
            assert!(!same_object(&a_doc, &make(over), &b_doc, &make(over)));
            // The sizes differ.
            assert!(!same_object(&a_doc, &make(fits), &b_doc, &make(over)));
        }
    }
}
