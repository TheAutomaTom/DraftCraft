//! An attribute's field follows the commands that change its block reference: editing the value
//! drops it (undo brings it back), a copy keeps the value as plain text, erasing the reference
//! leaves nothing behind, and renaming the tag or inserting the drawing as a file keeps it.

use draftcraft_engine::Session;
use draftcraft_engine::cmd::file::{IoHooks, set_io};
use draftcraft_engine::doc::{Drawing, EntityKind, Handle};
use serde_json::json;

#[path = "support/temp_dir.rs"]
mod temp_dir;

use temp_dir::TempDir;

const DXF: &str = include_str!("../../io/tests/it/attrib_field.dxf");
const REF: Handle = Handle(0x50);

/// The references with a field that would be saved, each with its value, after saving as DXF
/// and DWG and reading back; also checks that no field is left without its attribute.
fn saved(d: &Drawing) -> Vec<String> {
    let mut all = Vec::new();
    for name in ["x.dxf", "x.dwg"] {
        let back = draftcraft_io::read(&draftcraft_io::write(d, name).unwrap(), name).unwrap();
        let stores = std::iter::once(&back.model).chain(back.blocks.values().map(|b| &b.entities));
        let mut values: Vec<String> = stores
            .flat_map(|s| s.iter())
            .filter_map(|e| match &e.kind {
                EntityKind::Insert(i) => Some((e.handle, i)),
                _ => None,
            })
            .flat_map(|(h, i)| back.foreign.attrib_extras(h, i).into_iter().map(|(k, _)| i.attribs[k].text.value.clone()).collect::<Vec<_>>())
            .collect();
        values.sort();
        assert_eq!(back.foreign.objects.iter().filter(|o| o.kind == "FIELD").count(), values.len(), "{name}: no field without its attribute");
        all.push(values);
    }
    assert_eq!(all[0], all[1], "DXF and DWG agree");
    all.pop().unwrap()
}

fn session() -> Session {
    let mut s = Session::new();
    s.open_drawing(draftcraft_io::read(DXF.as_bytes(), "a.dxf").unwrap(), "a", None);
    s
}

#[test]
fn editing_erasing_copying_and_undo() {
    let mut s = session();
    assert_eq!(saved(s.doc().unwrap()), ["A-1", "A-2"], "as opened");

    s.execute("move", &json!({ "handles": [REF.hex()], "delta": [3, 4] })).unwrap();
    assert_eq!(saved(s.doc().unwrap()), ["A-1", "A-2"], "moved");

    s.execute("attedit", &json!({ "handle": REF.hex(), "values": { "NUMBER": "B-9" } })).unwrap();
    assert_eq!(saved(s.doc().unwrap()), ["A-2"], "edited");
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(saved(s.doc().unwrap()), ["A-1", "A-2"], "edit undone");

    s.execute("copy", &json!({ "handles": [REF.hex()], "delta": [100, 0] })).unwrap();
    assert_eq!(saved(s.doc().unwrap()), ["A-1", "A-2"], "the copy has the value as plain text");

    s.execute("erase", &json!({ "handles": [REF.hex()] })).unwrap();
    assert_eq!(saved(s.doc().unwrap()), ["A-2"], "erased");
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(saved(s.doc().unwrap()), ["A-1", "A-2"], "erase undone");

    s.execute("explode", &json!({ "handles": [REF.hex()] })).unwrap();
    assert_eq!(saved(s.doc().unwrap()), ["A-2"], "exploded");
}

#[test]
fn a_renamed_tag_keeps_its_field() {
    // The fixture's block with definitions for its two attributes.
    let def = |h: &str, tag: &str| {
        format!(
            "0\nATTDEF\n5\n{h}\n330\n20\n100\nAcDbEntity\n8\n0\n100\nAcDbText\n10\n0.0\n20\n0.0\n30\n0.0\n40\n2.5\n1\n-\n100\nAcDbAttributeDefinition\n3\n{tag}\n2\n{tag}\n70\n0\n"
        )
    };
    // A checkout on Windows may give the fixture CRLF line ends.
    let dxf =
        DXF.replace("\r\n", "\n").replacen("0\nENDBLK\n5\n21\n", &format!("{}{}0\nENDBLK\n5\n21\n", def("80", "SCALE"), def("81", "NUMBER")), 1);
    let mut s = Session::new();
    s.open_drawing(draftcraft_io::read(dxf.as_bytes(), "a.dxf").unwrap(), "a", None);
    s.execute("battman", &json!({ "name": "TITLE", "action": "edit", "tag": "NUMBER", "newTag": "SHEETNO" })).unwrap();
    let d = s.doc().unwrap();
    let Some(EntityKind::Insert(i)) = d.entity(REF).map(|e| &e.kind) else { panic!("the reference") };
    assert!(i.attribs.iter().any(|a| a.tag == "SHEETNO"), "renamed");
    assert_eq!(saved(d), ["A-1", "A-2"]);
}

#[test]
fn a_drawing_inserted_as_a_file_keeps_its_attributes_fields() {
    set_io(IoHooks {
        read: |bytes, name| draftcraft_io::read(bytes, name).map_err(|e| e.to_string()),
        write: |d, name| draftcraft_io::write(d, name).map_err(|e| e.to_string()),
        plot: None,
    });
    let dir = TempDir::new("insert-file-attrib-field");
    let path = dir.file("sheet.dxf", DXF);
    let mut s = Session::new();
    s.execute("insert", &json!({ "name": "BORDER", "file": path, "at": [0, 0] })).unwrap();
    let d = s.doc().unwrap();
    // The file's own two, the one in its model space and the one in its block SHEET.
    let stores = d.blocks.values().flat_map(|b| b.entities.iter());
    let kept: usize = stores
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) => Some(d.foreign.attrib_extras(e.handle, i).len()),
            _ => None,
        })
        .sum();
    assert_eq!(kept, 2);
}
