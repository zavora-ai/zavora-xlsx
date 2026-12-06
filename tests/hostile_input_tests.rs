//! Malformed and hostile workbooks open without panicking, and their parts stay attached to
//! the sheets they belong to.

use std::io::{Cursor, Read, Write};

use zavora_xlsx::reader::streaming_reader::StreamingReader;
use zavora_xlsx::*;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

/// Every entry of a zip archive, in order.
fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut file = archive.by_index(i).unwrap();
            let name = file.name().unwrap().into_owned();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (name, data)
        })
        .collect()
}

fn rezip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        writer
            .start_file(name.as_str(), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A workbook written by this crate whose first sheet part is replaced by `sheet_xml`.
fn workbook_with_sheet_xml(sheet_xml: &str) -> Vec<u8> {
    let mut wb = Workbook::new();
    wb.worksheet(0).unwrap().write(0, 0, "placeholder").unwrap();
    let mut parts = entries(&wb.save_to_buffer().unwrap());
    let sheet = parts
        .iter_mut()
        .find(|(name, _)| name == "xl/worksheets/sheet1.xml")
        .expect("sheet part");
    sheet.1 = sheet_xml.as_bytes().to_vec();
    rezip(&parts)
}

const HOSTILE_SHEET: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<cols><col min="0" max="0" width="12" customWidth="1" outlineLevel="1"/><col min="2" max="2" width="20" customWidth="1"/></cols>
<sheetData>
<row r="0" ht="30" customHeight="1" outlineLevel="1"><c r="C5" t="str"><v>row zero</v></c></row>
<row r="1">
<c r="A1" t="str"><v>ok</v></c>
<c r="AAAAAAAAAAAAAAAAAAAA1"><v>1</v></c>
<c r="XFE1"><v>2</v></c>
<c r="B1048577"><v>3</v></c>
<c r="B1"><v>42</v></c>
</row>
</sheetData>
<rowBreaks count="1" manualBreakCount="1"><brk id="0" max="16383" man="1"/></rowBreaks>
</worksheet>"#;

#[test]
fn out_of_range_references_and_zero_indices_do_not_panic_or_wrap() {
    let bytes = workbook_with_sheet_xml(HOSTILE_SHEET);

    let wb = Workbook::open_readonly_from_buffer(&bytes).expect("read-only open");
    let ws = wb.worksheet_ref(0).unwrap();
    assert_eq!(ws.read_cell(0, 0), CellValue::String("ok".into()));
    assert_eq!(ws.read_cell(0, 1), CellValue::Number(42.0));
    // The references past XFD and row 1048576 are dropped, not wrapped onto real cells.
    assert_eq!(ws.used_range(), Some((0, 0, 4, 2)));

    let mut wb = Workbook::open_from_buffer(&bytes).expect("edit open");
    let ws = wb.worksheet(0).expect("edit-mode parse");
    assert_eq!(ws.read_cell(0, 1), CellValue::Number(42.0));
    wb.save_to_buffer().expect("save after hostile open");

    let reader = StreamingReader::from_buffer(bytes).expect("streaming open");
    let mut rows = reader.sheet(0).expect("streaming sheet");
    while rows.next_row().expect("streaming row").is_some() {}
}

#[test]
fn hostile_cell_references_in_a_public_parser_are_errors() {
    assert!(utility::parse_cell_ref("AAAAAAAAAAAAAAAAAAAA1").is_err());
    assert!(utility::parse_range_ref("A1:AAAAAAAAAAAAAAAAAAAA9").is_err());
}

/// A two-sheet workbook whose second sheet holds an external hyperlink, re-zipped so that the
/// first sheet lives in `sheet2.xml` and the second in `sheet1.xml`.
fn workbook_with_swapped_sheet_parts() -> Vec<u8> {
    let mut wb = Workbook::new();
    wb.worksheet(0).unwrap().write(0, 0, "first").unwrap();
    wb.add_worksheet();
    wb.worksheet(1)
        .unwrap()
        .write_url(0, 0, "https://example.com/report", "report")
        .unwrap();
    let parts = entries(&wb.save_to_buffer().unwrap());

    let swap = |name: &str| -> String {
        match name {
            "xl/worksheets/sheet1.xml" => "xl/worksheets/sheet2.xml".into(),
            "xl/worksheets/sheet2.xml" => "xl/worksheets/sheet1.xml".into(),
            "xl/worksheets/_rels/sheet1.xml.rels" => "xl/worksheets/_rels/sheet2.xml.rels".into(),
            "xl/worksheets/_rels/sheet2.xml.rels" => "xl/worksheets/_rels/sheet1.xml.rels".into(),
            other => other.into(),
        }
    };
    let swapped: Vec<(String, Vec<u8>)> = parts
        .into_iter()
        .map(|(name, data)| {
            let data = if name == "xl/_rels/workbook.xml.rels" {
                String::from_utf8(data)
                    .unwrap()
                    .replace("worksheets/sheet1.xml", "worksheets/SWAP.xml")
                    .replace("worksheets/sheet2.xml", "worksheets/sheet1.xml")
                    .replace("worksheets/SWAP.xml", "worksheets/sheet2.xml")
                    .into_bytes()
            } else {
                data
            };
            (swap(&name), data)
        })
        .collect();
    rezip(&swapped)
}

#[test]
fn sheet_relationships_follow_the_sheet_part_not_its_position() {
    let bytes = workbook_with_swapped_sheet_parts();

    let wb = Workbook::open_readonly_from_buffer(&bytes).unwrap();
    assert_eq!(
        wb.worksheet_ref(0).unwrap().read_cell(0, 0),
        CellValue::String("first".into())
    );
    assert!(wb.worksheet_ref(0).unwrap().hyperlinks().is_empty());
    let links = wb.worksheet_ref(1).unwrap().hyperlinks();
    assert_eq!(links.len(), 1, "hyperlink lost from the second sheet");
    assert_eq!(links[0].url, "https://example.com/report");

    // Editing and saving writes each sheet with its own relationships.
    let mut wb = Workbook::open_from_buffer(&bytes).unwrap();
    wb.worksheet(0).unwrap().write(1, 0, "edited").unwrap();
    let saved = wb.save_to_buffer().unwrap();
    let reopened = Workbook::open_readonly_from_buffer(&saved).unwrap();
    assert!(reopened.worksheet_ref(0).unwrap().hyperlinks().is_empty());
    let links = reopened.worksheet_ref(1).unwrap().hyperlinks();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].url, "https://example.com/report");
}
