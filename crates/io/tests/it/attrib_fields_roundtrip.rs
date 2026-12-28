//! Fields of block references' attributes (`ACAD_FIELD` in an ATTRIB's extension dictionary)
//! survive DXF and DWG, on the same attribute of the same reference, those of a reference inside
//! a block definition too. Readers left an ATTRIB's extension dictionary out, so the field was
//! lost when the drawing was saved.

use std::collections::BTreeSet;

use draftcraft_doc::{Drawing, Entity, EntityKind, Handle, Insert};
use draftcraft_io::{SaveOptions, Version};

const DXF: &str = include_str!("attrib_field.dxf");

fn inserts(d: &Drawing) -> impl Iterator<Item = (Handle, &Insert)> {
    let stores = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities)).chain(d.blocks.values().map(|b| &b.entities));
    stores.flat_map(|s| s.iter()).filter_map(|e: &std::sync::Arc<Entity>| match &e.kind {
        EntityKind::Insert(i) => Some((e.handle, i)),
        _ => None,
    })
}

/// Each attribute field: (reference, tag, attribute value, field code, field value text).
fn fields(d: &Drawing) -> BTreeSet<(Handle, String, String, String, String)> {
    let mut out = BTreeSet::new();
    for (h, i) in inserts(d) {
        for (k, x) in d.foreign.attrib_extras(h, i) {
            let Some(root) = x.extra.xdict else { continue };
            for o in d.foreign.tree(root).iter().filter_map(|t| d.foreign.objects.iter().find(|o| o.handle == *t)) {
                if o.kind == "FIELD" {
                    let group = |c: i32| o.tags.iter().find(|t| t.code == c).map(|t| t.value.clone()).unwrap_or_default();
                    // The object the code names is the reference itself, by its handle.
                    assert_eq!(group(331), h.hex(), "the field names its reference");
                    out.insert((h, x.tag.clone(), i.attribs[k].text.value.clone(), group(2), group(301)));
                }
            }
        }
    }
    out
}

fn expected() -> BTreeSet<(Handle, String, String, String, String)> {
    let code = "\\AcObjProp Object(%<\\_ObjIdx 0>%).Name";
    [(0x50, "A-1"), (0x60, "A-2")].into_iter().map(|(h, v)| (Handle(h), "NUMBER".into(), v.into(), code.into(), v.into())).collect()
}

#[test]
fn attribute_fields_survive_dxf_and_dwg() {
    let d = draftcraft_io::read(DXF.as_bytes(), "a.dxf").unwrap();
    assert_eq!(fields(&d), expected(), "as read");
    assert!(d.foreign.entities.is_empty(), "nothing is kept under an attribute's own handle");
    for (first, second) in [("x.dxf", "y.dwg"), ("x.dwg", "y.dxf"), ("x.dwg", "y.dwg")] {
        let back = draftcraft_io::read(&draftcraft_io::write(&d, first).unwrap(), first).unwrap();
        assert_eq!(fields(&back), expected(), "{first}");
        let again = draftcraft_io::read(&draftcraft_io::write(&back, second).unwrap(), second).unwrap();
        assert_eq!(fields(&again), expected(), "{first} then {second}");
        assert_eq!(again.foreign.objects.iter().filter(|o| o.kind == "FIELD").count(), 2, "{first} then {second}");
    }
    for version in [Version::R2000, Version::R2004, Version::R2007, Version::R2010, Version::R2013] {
        let bytes = draftcraft_io::write_with(&d, "x.dwg", &SaveOptions { version: Some(version), binary: false }).unwrap();
        let back = draftcraft_io::read(&bytes, "x.dwg").unwrap();
        assert_eq!(fields(&back).len(), 2, "{version:?}");
    }
}

/// An edited value is not the field's any more: it is saved as plain text, and nothing of the
/// field is left behind.
#[test]
fn an_edited_or_erased_attribute_leaves_no_field_behind() {
    let d = draftcraft_io::read(DXF.as_bytes(), "a.dxf").unwrap();
    let mut edited = d.clone();
    edited.model.modify(Handle(0x50), |e| {
        if let EntityKind::Insert(i) = &mut e.kind {
            i.attribs[1].text.value = "B-9".into();
        }
    });
    let mut erased = d.clone();
    erased.model.remove(Handle(0x50));
    for (what, d) in [("edited", &edited), ("erased", &erased)] {
        for name in ["x.dxf", "x.dwg"] {
            let back = draftcraft_io::read(&draftcraft_io::write(d, name).unwrap(), name).unwrap();
            assert_eq!(fields(&back).into_iter().map(|f| f.0).collect::<Vec<_>>(), [Handle(0x60)], "{what} {name}");
            assert_eq!(back.foreign.objects.iter().filter(|o| o.kind == "FIELD").count(), 1, "{what} {name}");
        }
    }
    let back = draftcraft_io::read(&draftcraft_io::write(&edited, "x.dwg").unwrap(), "x.dwg").unwrap();
    let value = inserts(&back).find(|(h, _)| *h == Handle(0x50)).map(|(_, i)| i.attribs[1].text.value.clone());
    assert_eq!(value.as_deref(), Some("B-9"), "the edit stays");
}

/// ATTRIB records that don't belong to a reference, or repeat a handle, are no reason to panic.
#[test]
fn stray_attributes_do_not_panic() {
    for dxf in [DXF.replace("0\nINSERT\n5\n50\n", "0\nLINE\n5\n50\n"), DXF.replace("5\n51\n", "5\n50\n"), DXF.replace("5\n51\n", "5\n52\n")] {
        let d = draftcraft_io::read(dxf.as_bytes(), "a.dxf").unwrap();
        for name in ["x.dxf", "x.dwg"] {
            let bytes = draftcraft_io::write(&d, name).unwrap();
            draftcraft_io::read(&bytes, name).unwrap();
        }
    }
}
