use crate::xml::xml_writer::XmlWriter;

pub fn write_rels(rels: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut w = XmlWriter::new();
    w.declaration();
    w.start_tag(
        "Relationships",
        &[(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/relationships",
        )],
    );
    for &(id, rel_type, target) in rels {
        if rel_type.contains("hyperlink") {
            w.empty_tag(
                "Relationship",
                &[
                    ("Id", id),
                    ("Type", rel_type),
                    ("Target", target),
                    ("TargetMode", "External"),
                ],
            );
        } else {
            w.empty_tag(
                "Relationship",
                &[("Id", id), ("Type", rel_type), ("Target", target)],
            );
        }
    }
    w.end_tag("Relationships");
    w.into_bytes()
}

#[allow(dead_code)]
pub fn write_root_rels() -> Vec<u8> {
    write_rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "xl/workbook.xml",
    )])
}

pub fn write_workbook_rels(sheet_count: usize, has_vba: bool, pivot_count: usize) -> Vec<u8> {
    write_workbook_rels_with_chartsheets(sheet_count, 0, has_vba, pivot_count)
}

pub fn write_workbook_rels_with_chartsheets(
    sheet_count: usize,
    chartsheet_count: usize,
    has_vba: bool,
    pivot_count: usize,
) -> Vec<u8> {
    write_workbook_rels_with_extras(sheet_count, chartsheet_count, has_vba, pivot_count, &[])
}

/// Like [`write_workbook_rels_with_chartsheets`], followed by `extras` as
/// `(relationship type, target)` pairs, numbered after the pivot caches.
pub fn write_workbook_rels_with_extras(
    sheet_count: usize,
    chartsheet_count: usize,
    has_vba: bool,
    pivot_count: usize,
    extras: &[(&str, &str)],
) -> Vec<u8> {
    let mut rels: Vec<(String, &str, String)> = Vec::new();
    for i in 0..sheet_count {
        rels.push((
            format!("rId{}", i + 1),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet",
            format!("worksheets/sheet{}.xml", i + 1),
        ));
    }
    for i in 0..chartsheet_count {
        rels.push((
            format!("rId{}", sheet_count + i + 1),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet",
            format!("chartsheets/sheet{}.xml", i + 1),
        ));
    }
    let mut next = sheet_count + chartsheet_count + 1;
    rels.push((
        format!("rId{next}"),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml".into(),
    ));
    next += 1;
    rels.push((
        format!("rId{next}"),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings",
        "sharedStrings.xml".into(),
    ));
    next += 1;
    rels.push((
        format!("rId{next}"),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
        "theme/theme1.xml".into(),
    ));
    if has_vba {
        next += 1;
        rels.push((
            format!("rId{next}"),
            "http://schemas.microsoft.com/office/2006/relationships/vbaProject",
            "vbaProject.bin".into(),
        ));
    }
    for i in 0..pivot_count {
        next += 1;
        rels.push((format!("rId{next}"), "http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition", format!("pivotCache/pivotCacheDefinition{}.xml", i + 1)));
    }
    for &(rel_type, target) in extras {
        next += 1;
        rels.push((format!("rId{next}"), rel_type, target.to_string()));
    }

    let refs: Vec<(&str, &str, &str)> = rels
        .iter()
        .map(|(a, b, c)| (a.as_str(), *b, c.as_str()))
        .collect();
    write_rels(&refs)
}
