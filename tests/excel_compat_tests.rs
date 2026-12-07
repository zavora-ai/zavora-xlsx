//! Regressions for workbooks Microsoft Excel opened only through a repair prompt, and for
//! formula results that were cached wrongly. Each test asserts on the XML of the saved parts.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;
use zavora_xlsx::{
    BoxWhiskerChart, CellValue, Chart, ChartType, ConditionalFormatDataBar, ConditionalFormatText,
    FormControl, FunnelChart, HistogramChart, Image, MapChart, PivotAggregation, PivotTable, Shape,
    ShapeType, Sparkline, SparklineType, SunburstChart, Table, TextOperator, ThreadedComment,
    WaterfallChart, WaterfallPointType, Workbook,
};

/// Every part of a saved package, by name.
fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = BTreeMap::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).unwrap();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        out.insert(f.name().unwrap().to_string(), data);
    }
    out
}

fn text(parts: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(
        parts
            .get(name)
            .unwrap_or_else(|| panic!("no part {name}"))
            .clone(),
    )
    .unwrap()
}

/// Parses `xml` resolving every element and attribute prefix; returns the undeclared ones.
fn undeclared_prefixes(xml: &[u8]) -> Vec<String> {
    let mut reader = NsReader::from_reader(xml);
    let mut buf = Vec::new();
    let mut problems = Vec::new();
    loop {
        match reader.read_resolved_event_into(&mut buf) {
            Ok((ns, Event::Start(e))) | Ok((ns, Event::Empty(e))) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if let ResolveResult::Unknown(p) = ns {
                    problems.push(format!(
                        "element {name}: prefix {}",
                        String::from_utf8_lossy(&p)
                    ));
                }
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
                    if key == "xmlns" || key.starts_with("xmlns:") || key.starts_with("xml:") {
                        continue;
                    }
                    if let (ResolveResult::Unknown(p), _) =
                        reader.resolver().resolve_attribute(attr.key)
                    {
                        problems.push(format!(
                            "attribute {key} on {name}: prefix {}",
                            String::from_utf8_lossy(&p)
                        ));
                    }
                    if key == "mc:Ignorable" {
                        let value = String::from_utf8_lossy(&attr.value).into_owned();
                        for prefix in value.split_whitespace() {
                            let qname = format!("{prefix}:x");
                            let bound = reader
                                .resolver()
                                .resolve_element(quick_xml::name::QName(qname.as_bytes()));
                            if matches!(bound.0, ResolveResult::Unknown(_)) {
                                problems.push(format!("mc:Ignorable names undeclared {prefix}"));
                            }
                        }
                    }
                }
            }
            Ok((_, Event::Eof)) => break,
            Ok(_) => {}
            Err(e) => {
                problems.push(format!("not well-formed: {e}"));
                break;
            }
        }
        buf.clear();
    }
    problems
}

/// Checks the package: well-formed parts with declared prefixes, a content type for every
/// part, an existing part behind every internal relationship, and unique part names.
fn assert_valid_package(bytes: &[u8]) {
    let parts = parts(bytes);
    let mut problems = Vec::new();
    for (name, data) in &parts {
        if name.ends_with(".xml") || name.ends_with(".rels") || name.ends_with(".vml") {
            for p in undeclared_prefixes(data) {
                problems.push(format!("{name}: {p}"));
            }
        }
    }
    let ct = text(&parts, "[Content_Types].xml");
    for name in parts.keys() {
        if name == "[Content_Types].xml" {
            continue;
        }
        let ext = name.rsplit('.').next().unwrap_or("");
        let has_override = ct.contains(&format!("PartName=\"/{name}\""));
        let has_default = ct.contains(&format!("Extension=\"{ext}\""));
        if !has_override && !has_default {
            problems.push(format!("no content type for {name}"));
        }
    }
    for (name, data) in &parts {
        if !name.ends_with(".rels") {
            continue;
        }
        let dir = name
            .trim_end_matches(".rels")
            .rsplit_once("/_rels/")
            .map(|(d, _)| d.to_string())
            .unwrap_or_default();
        let xml = String::from_utf8_lossy(data);
        for rel in xml.split("<Relationship ").skip(1) {
            if rel.contains("TargetMode=\"External\"") {
                continue;
            }
            let target = rel
                .split("Target=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            let mut path: Vec<&str> = if dir.is_empty() {
                Vec::new()
            } else {
                dir.split('/').collect()
            };
            for seg in target.split('/') {
                match seg {
                    ".." => {
                        path.pop();
                    }
                    "." | "" => {}
                    s => path.push(s),
                }
            }
            let resolved = path.join("/");
            if !parts.contains_key(&resolved) {
                problems.push(format!("{name}: target {target} ({resolved}) is missing"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "package problems:\n{}",
        problems.join("\n")
    );
}

fn png() -> Vec<u8> {
    fn chunk(buf: &mut Vec<u8>, ct: &[u8; 4], data: &[u8]) {
        buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
        buf.extend_from_slice(ct);
        buf.extend_from_slice(data);
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in ct.iter().chain(data) {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        buf.extend_from_slice(&(!crc).to_be_bytes());
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
    chunk(
        &mut png,
        b"IDAT",
        &[
            0x78, 0x01, 0x62, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x00, 0x04, 0x00, 0x01,
        ],
    );
    chunk(&mut png, b"IEND", &[]);
    png
}

fn data_sheet(wb: &mut Workbook) {
    let ws = wb.worksheet(0).unwrap();
    for (r, (item, qty)) in [("Item", 0.0), ("Apple", 3.0), ("Pear", 5.0), ("Fig", 2.0)]
        .into_iter()
        .enumerate()
    {
        ws.write(r as u32, 0, item).unwrap();
        if r > 0 {
            ws.write(r as u32, 1, qty).unwrap();
        }
    }
    ws.write(0, 1, "Qty").unwrap();
}

fn column_chart() -> Chart {
    let mut chart = Chart::new(ChartType::Column);
    chart
        .add_series()
        .set_values("Sheet1!$B$2:$B$4")
        .set_categories("Sheet1!$A$2:$A$4");
    chart
}

/// A workbook using every feature the writer emits a part or extension for.
fn kitchen_sink() -> Workbook {
    let mut wb = Workbook::new();
    data_sheet(&mut wb);
    {
        let ws = wb.worksheet(0).unwrap();
        ws.add_conditional_format(1, 1, 3, 1, ConditionalFormatDataBar::new("#63BE7B"))
            .unwrap();
        ws.add_conditional_format(
            1,
            0,
            3,
            0,
            ConditionalFormatText::new(TextOperator::Contains, "p"),
        )
        .unwrap();
        ws.add_sparkline(1, 4, &Sparkline::new("Sheet1!B2:B4", SparklineType::Line))
            .unwrap();
        ws.insert_chart(6, 0, &column_chart()).unwrap();
        ws.insert_image(6, 8, &Image::from_buffer(&png()).unwrap())
            .unwrap();
        ws.add_shape(20, 0, &Shape::new(ShapeType::Rectangle, 100, 50))
            .unwrap();
        ws.add_comment(0, 0, "a note");
        ws.add_form_control(0, 6, FormControl::checkbox_with_link("Done", "$H$1"));
        ws.add_threaded_comment(1, 1, ThreadedComment::new("Ann", "Why 3?"));
        ws.ignore_error("number_stored_as_text", "A1:A4");
        let mut table = Table::new();
        table.set_name("Fruit");
        ws.add_table(0, 0, 3, 1, &table).unwrap();
    }
    wb.add_worksheet_with_name("Charts").unwrap();
    {
        let ws = wb.worksheet(1).unwrap();
        ws.insert_chart(0, 0, &column_chart()).unwrap();
        let mut hist = HistogramChart::new();
        hist.set_values(&[1.0, 2.0, 2.0, 3.0, 8.0]);
        hist.set_bin_count(3);
        ws.insert_histogram(0, 8, &hist).unwrap();
        let mut pareto = HistogramChart::pareto();
        pareto.set_values(&[1.0, 2.0, 2.0, 3.0, 8.0]);
        pareto.set_bin_width(2.0);
        ws.insert_histogram(16, 8, &pareto).unwrap();
        let mut map = MapChart::new();
        map.add_point("Kenya", 10.0);
        map.add_point("Uganda", 7.0);
        ws.insert_map(16, 0, &map).unwrap();
        let mut wf = WaterfallChart::new();
        wf.add_point("Start", 100.0, WaterfallPointType::Total);
        wf.add_point("Out", -20.0, WaterfallPointType::Decrease);
        ws.insert_waterfall(32, 0, &wf).unwrap();
        let mut funnel = FunnelChart::new();
        funnel.add_point("Leads", 100.0);
        funnel.add_point("Won", 10.0);
        ws.insert_funnel(32, 8, &funnel).unwrap();
        let mut sun = SunburstChart::new();
        sun.add_level(&["A", "B"]);
        sun.set_values(&[5.0, 3.0]);
        ws.insert_sunburst(48, 0, &sun).unwrap();
        let mut bw = BoxWhiskerChart::new();
        bw.add_data_set("s", &[1.0, 2.0, 3.0, 9.0]);
        ws.insert_box_whisker(48, 8, &bw).unwrap();
    }
    for (i, name) in ["PivotA", "PivotB"].into_iter().enumerate() {
        wb.add_worksheet_with_name(name).unwrap();
        let pt = PivotTable::new(&format!("PT{i}"), "Sheet1!$A$1:$B$4")
            .add_row_field("Item")
            .add_value_field("Qty", PivotAggregation::Sum);
        wb.worksheet(2 + i)
            .unwrap()
            .add_pivot_table(2, 0, &pt)
            .unwrap();
    }
    wb.add_chart_sheet("ChartSheet", column_chart()).unwrap();
    wb.define_name("Qtys", "=Sheet1!$B$2:$B$4");
    wb.add_custom_xml("urn:test", br#"<root xmlns="urn:test"/>"#);
    wb.set_custom_property("Reviewed", zavora_xlsx::CustomPropertyValue::Bool(true));
    wb.add_connection("DSN=Sales;", "SELECT 1");
    wb
}

#[test]
fn every_saved_part_declares_its_prefixes_and_resolves() {
    let bytes = kitchen_sink().save_to_buffer().unwrap();
    assert_valid_package(&bytes);
}

#[test]
fn a_data_bar_links_an_x14_rule_declared_in_its_extension() {
    let mut wb = Workbook::new();
    data_sheet(&mut wb);
    wb.worksheet(0)
        .unwrap()
        .add_conditional_format(1, 1, 4, 1, ConditionalFormatDataBar::new("#63BE7B"))
        .unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let sheet = text(&parts(&bytes), "xl/worksheets/sheet1.xml");
    let id = "{00000000-0000-4000-8000-000000000001}";
    assert!(sheet.contains(&format!(
        "<ext xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\" \
         uri=\"{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}\"><x14:id>{id}</x14:id></ext>"
    )));
    assert!(sheet.contains(&format!(
        "<x14:cfRule type=\"dataBar\" id=\"{id}\"><x14:dataBar minLength=\"0\" maxLength=\"100\" \
         gradient=\"0\">"
    )));
    assert!(sheet.contains("<xm:sqref>B2:B5</xm:sqref>"));
    assert!(sheet.ends_with("</extLst></worksheet>"));
    assert!(undeclared_prefixes(sheet.as_bytes()).is_empty());
}

#[test]
fn a_chart_sheet_and_a_chart_on_a_later_sheet_get_distinct_drawings() {
    let mut wb = Workbook::new();
    data_sheet(&mut wb);
    wb.add_worksheet_with_name("Charts").unwrap();
    wb.worksheet(1)
        .unwrap()
        .insert_chart(0, 0, &column_chart())
        .unwrap();
    wb.add_chart_sheet("CS", column_chart()).unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let parts = parts(&bytes);
    assert!(parts.contains_key("xl/drawings/drawing2.xml"));
    assert!(parts.contains_key("xl/drawings/drawing3.xml"));
    assert!(
        text(&parts, "xl/chartsheets/_rels/sheet1.xml.rels").contains("../drawings/drawing3.xml")
    );
    assert_valid_package(&bytes);
}

#[test]
fn pivot_tables_on_two_sheets_get_their_own_parts() {
    let mut wb = Workbook::new();
    data_sheet(&mut wb);
    for i in 0..2 {
        wb.add_worksheet_with_name(&format!("P{i}")).unwrap();
        let pt = PivotTable::new(&format!("PT{i}"), "Sheet1!$A$1:$B$4")
            .add_row_field("Item")
            .add_value_field("Qty", PivotAggregation::Sum);
        wb.worksheet(1 + i)
            .unwrap()
            .add_pivot_table(0, 0, &pt)
            .unwrap();
    }
    let bytes = wb.save_to_buffer().unwrap();
    let parts = parts(&bytes);
    assert!(parts.contains_key("xl/pivotTables/pivotTable1.xml"));
    assert!(parts.contains_key("xl/pivotTables/pivotTable2.xml"));
    assert_valid_package(&bytes);
}

#[test]
fn defined_names_are_stored_without_a_leading_equals_sign() {
    let mut wb = Workbook::new();
    wb.define_name("Vals", "=Sheet1!$B$2:$B$5");
    wb.define_name_scoped("Local", " =Sheet1!$A$1", 0);
    wb.add_named_range("Rate", "=0.16", zavora_xlsx::DefinedNameScope::Workbook)
        .unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let xml = text(&parts(&bytes), "xl/workbook.xml");
    assert!(xml.contains("<definedName name=\"Vals\">Sheet1!$B$2:$B$5</definedName>"));
    assert!(
        xml.contains("<definedName name=\"Local\" localSheetId=\"0\">Sheet1!$A$1</definedName>")
    );
    assert!(xml.contains("<definedName name=\"Rate\">0.16</definedName>"));
}

#[test]
fn invalid_or_duplicate_names_are_refused() {
    use zavora_xlsx::workbook::validate_defined_name;
    for bad in [
        "",
        "A1",
        "R1C1",
        "R2",
        "C3",
        "r",
        "Tax Rate",
        "1st",
        "_xlnm.Print_Area",
        "TAX2026",
    ] {
        assert!(validate_defined_name(bad).is_err(), "{bad} was accepted");
    }
    for good in ["TaxRate", "_total", "Q1.Sales", "\\Net", "XFE1"] {
        assert!(validate_defined_name(good).is_ok(), "{good} was refused");
    }
    let mut wb = Workbook::new();
    wb.add_named_range("Rate", "0.1", zavora_xlsx::DefinedNameScope::Workbook)
        .unwrap();
    assert!(
        wb.add_named_range("RATE", "0.2", zavora_xlsx::DefinedNameScope::Workbook)
            .is_err()
    );
}

#[test]
fn histograms_are_binned_column_series_and_maps_use_geography_attributes() {
    let bytes = kitchen_sink().save_to_buffer().unwrap();
    let parts = parts(&bytes);
    let chartex: Vec<String> = parts
        .keys()
        .filter(|n| n.starts_with("xl/charts/chartEx"))
        .map(|n| text(&parts, n))
        .collect();
    let all = chartex.join("\n");
    assert!(!all.contains("layoutId=\"histogram\""));
    assert!(all.contains("<cx:binning intervalClosed=\"r\"><cx:binCount val=\"3\"/></cx:binning>"));
    assert!(all.contains("<cx:binning intervalClosed=\"r\"><cx:binSize val=\"2\"/></cx:binning>"));
    assert!(all.contains("layoutId=\"paretoLine\" ownerIdx=\"0\""));
    assert!(!all.contains("cx:geoProjection"));
    assert!(all.contains(
        "<cx:geography projectionType=\"mercator\" viewedRegionType=\"countryRegionList\""
    ));
}

#[test]
fn gradient_stops_stay_within_one_hundred_percent() {
    let mut wb = Workbook::new();
    data_sheet(&mut wb);
    let mut chart = column_chart();
    chart
        .add_series()
        .set_values("Sheet1!$B$2:$B$4")
        .set_gradient(vec![([0x44, 0x72, 0xC4], 0.0), ([0xA9, 0xC4, 0xEB], 100.0)]);
    wb.worksheet(0).unwrap().insert_chart(5, 0, &chart).unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let xml = text(&parts(&bytes), "xl/charts/chart1.xml");
    assert!(xml.contains("<a:gs pos=\"100000\">"));
    assert!(!xml.contains("pos=\"10000000\""));
}

#[test]
fn form_controls_alone_do_not_point_at_a_comments_part() {
    let mut wb = Workbook::new();
    wb.worksheet(0)
        .unwrap()
        .add_form_control(0, 0, FormControl::checkbox("Done"));
    let bytes = wb.save_to_buffer().unwrap();
    let parts = parts(&bytes);
    let rels = text(&parts, "xl/worksheets/_rels/sheet1.xml.rels");
    assert!(!rels.contains("comments"));
    assert!(rels.contains("vmlDrawing1.vml"));
    assert!(!text(&parts, "[Content_Types].xml").contains("/xl/comments1.xml"));
    assert_valid_package(&bytes);
}

#[test]
fn ignored_errors_use_excel_attribute_names_before_the_drawing() {
    let mut wb = Workbook::new();
    data_sheet(&mut wb);
    let ws = wb.worksheet(0).unwrap();
    ws.ignore_error("number_stored_as_text", "A1:A4");
    ws.ignore_error("not_a_kind", "B1");
    ws.insert_chart(6, 0, &column_chart()).unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let sheet = text(&parts(&bytes), "xl/worksheets/sheet1.xml");
    assert!(sheet.contains(
        "<ignoredErrors><ignoredError sqref=\"A1:A4\" numberStoredAsText=\"1\"/></ignoredErrors><drawing"
    ));
    assert!(!sheet.contains("not_a_kind"));
}

#[test]
fn text_rules_are_relative_to_their_range_and_escape_quotes() {
    let mut wb = Workbook::new();
    let rule = ConditionalFormatText::new(TextOperator::Contains, "say \"hi\"");
    wb.worksheet(0)
        .unwrap()
        .add_conditional_format(4, 2, 9, 2, rule)
        .unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let sheet = text(&parts(&bytes), "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<formula>NOT(ISERROR(SEARCH(\"say \"\"hi\"\"\",C5)))</formula>"));
}

#[test]
fn custom_parts_are_linked_from_the_package() {
    let bytes = kitchen_sink().save_to_buffer().unwrap();
    let parts = parts(&bytes);
    assert!(text(&parts, "_rels/.rels").contains("Target=\"docProps/custom.xml\""));
    let wb_rels = text(&parts, "xl/_rels/workbook.xml.rels");
    assert!(wb_rels.contains("Target=\"../customXml/item1.xml\""));
    assert!(wb_rels.contains("Target=\"connections.xml\""));
    assert!(text(&parts, "customXml/_rels/item1.xml.rels").contains("itemProps1.xml"));
    assert!(
        text(&parts, "customXml/itemProps1.xml")
            .contains("ds:itemID=\"{00000000-0000-4000-8000-000000000001}\"")
    );
}

// ── Formula results ──

fn cached(wb: &mut Workbook, sheet: usize, row: u32, col: u16) -> CellValue {
    match wb.worksheet(sheet).unwrap().read_cell(row, col) {
        CellValue::Formula { cached_value, .. } => *cached_value,
        other => panic!("not a formula: {other:?}"),
    }
}

fn sumif_workbook() -> Workbook {
    let mut wb = Workbook::new();
    let ws = wb.worksheet(0).unwrap();
    for (r, (cat, amt)) in [("x", 10.0), ("y", 20.0), ("x", 30.0)]
        .into_iter()
        .enumerate()
    {
        ws.write(r as u32 + 1, 0, cat).unwrap();
        ws.write(r as u32 + 1, 1, amt).unwrap();
    }
    ws.write_formula(4, 1, "SUM(B2:B4)").unwrap();
    wb.add_worksheet_with_name("Summary").unwrap();
    wb.define_name("Amts", "=Sheet1!$B$2:$B$4");
    let ws = wb.worksheet(1).unwrap();
    ws.write(0, 0, "x").unwrap();
    ws.write(1, 0, "y").unwrap();
    ws.write_formula(0, 1, "SUMIF(Sheet1!A2:A4, A1, Sheet1!B2:B4)")
        .unwrap();
    ws.write_formula(1, 1, "SUMIF(Sheet1!A2:A4, A2, Sheet1!B2:B4)")
        .unwrap();
    ws.write_formula(2, 1, "Sheet1!B2").unwrap();
    ws.write_formula(3, 1, "SUM(Amts)").unwrap();
    ws.write_formula(4, 1, "IF(Sheet1!B5>50,\"big\",\"small\")")
        .unwrap();
    ws.write_formula(5, 1, "PI()*0+7").unwrap();
    wb
}

#[test]
fn cross_sheet_references_and_names_are_computed() {
    let mut wb = sumif_workbook();
    let report = wb.recalculate_report();
    assert!(report.is_complete(), "{:?}", report.not_computed);
    assert_eq!(cached(&mut wb, 0, 4, 1), CellValue::Number(60.0));
    assert_eq!(cached(&mut wb, 1, 0, 1), CellValue::Number(40.0));
    assert_eq!(cached(&mut wb, 1, 1, 1), CellValue::Number(20.0));
    assert_eq!(cached(&mut wb, 1, 2, 1), CellValue::Number(10.0));
    assert_eq!(cached(&mut wb, 1, 3, 1), CellValue::Number(60.0));
    assert_eq!(cached(&mut wb, 1, 4, 1), CellValue::String("big".into()));
    assert_eq!(cached(&mut wb, 1, 5, 1), CellValue::Number(7.0));
}

#[test]
fn computed_results_are_written_with_their_type() {
    let mut wb = sumif_workbook();
    wb.recalculate().unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let parts = parts(&bytes);
    let summary = text(&parts, "xl/worksheets/sheet2.xml");
    assert!(summary.contains("<f>SUMIF(Sheet1!A2:A4, A1, Sheet1!B2:B4)</f><v>40</v>"));
    assert!(summary.contains("t=\"str\"><f>IF(Sheet1!B5&gt;50,\"big\",\"small\")</f><v>big</v>"));
    let wb_xml = text(&parts, "xl/workbook.xml");
    assert!(wb_xml.contains("fullCalcOnLoad=\"1\""));
}

#[test]
fn formulas_the_engine_cannot_compute_get_no_cached_value() {
    let mut wb = Workbook::new();
    let ws = wb.worksheet(0).unwrap();
    ws.write(0, 0, 4.0).unwrap();
    ws.write_formula(0, 1, "SUMPRODUCT(A1:A2)").unwrap();
    ws.write_formula(0, 2, "B1*2").unwrap();
    ws.write_formula(0, 3, "Missing!A1").unwrap();
    ws.write_formula(0, 4, "NoSuchName+1").unwrap();
    ws.write_formula(0, 5, "TODAY()").unwrap();
    ws.write_formula(0, 6, "A1*3").unwrap();
    let report = wb.recalculate_report();
    let cells: BTreeSet<&str> = report
        .not_computed
        .iter()
        .map(|n| n.cell.as_str())
        .collect();
    assert_eq!(cells, BTreeSet::from(["B1", "C1", "D1", "E1", "F1"]));
    assert_eq!(cached(&mut wb, 0, 0, 6), CellValue::Number(12.0));
    let bytes = wb.save_to_buffer().unwrap();
    let sheet = text(&parts(&bytes), "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<c r=\"B1\"><f>SUMPRODUCT(A1:A2)</f></c>"));
    assert!(sheet.contains("<c r=\"C1\"><f>B1*2</f></c>"));
    assert!(sheet.contains("<c r=\"G1\"><f>A1*3</f><v>12</v></c>"));
}

#[test]
fn a_circular_reference_is_reported_and_the_rest_is_computed() {
    let mut wb = Workbook::new();
    let ws = wb.worksheet(0).unwrap();
    ws.write(0, 0, 2.0).unwrap();
    ws.write_formula(0, 1, "C1+1").unwrap();
    ws.write_formula(0, 2, "B1+1").unwrap();
    ws.write_formula(0, 3, "A1*5").unwrap();
    let report = wb.recalculate_report();
    assert_eq!(
        report.circular,
        vec!["Sheet1!B1".to_string(), "Sheet1!C1".to_string()]
    );
    assert_eq!(cached(&mut wb, 0, 0, 3), CellValue::Number(10.0));
    assert_eq!(cached(&mut wb, 0, 0, 1), CellValue::Empty);
    assert!(
        wb.recalculate()
            .unwrap_err()
            .to_string()
            .contains("Sheet1!B1")
    );
}

#[test]
fn text_stays_readable_after_a_save() {
    let mut wb = sumif_workbook();
    wb.save_to_buffer().unwrap();
    assert_eq!(
        wb.worksheet(1).unwrap().read_cell(0, 0),
        CellValue::String("x".into())
    );
    // A second save recalculates from the same text criteria.
    wb.recalculate_report();
    assert_eq!(cached(&mut wb, 1, 0, 1), CellValue::Number(40.0));
}

#[test]
fn a_result_given_by_the_caller_is_kept_when_the_engine_cannot_compute() {
    let mut wb = Workbook::new();
    wb.worksheet(0)
        .unwrap()
        .write_formula_with_result(0, 0, "SUMPRODUCT(B1:B2)", 42.0)
        .unwrap();
    wb.recalculate_report();
    assert_eq!(cached(&mut wb, 0, 0, 0), CellValue::Number(42.0));
}

#[test]
fn formats_set_in_this_session_read_back_before_saving() {
    let mut wb = Workbook::new();
    let ws = wb.worksheet(0).unwrap();
    ws.write(0, 0, "head").unwrap();
    ws.set_range_format(0, 0, 0, 3, &zavora_xlsx::Format::new().bold())
        .unwrap();
    assert!(ws.cell_format(0, 0).unwrap().is_bold());
    assert!(ws.cell_format(5, 5).is_none());
    // And after a save has applied them.
    wb.save_to_buffer().unwrap();
    assert!(
        wb.worksheet(0)
            .unwrap()
            .cell_format(0, 0)
            .unwrap()
            .is_bold()
    );
}

#[test]
fn a_single_cell_is_a_range() {
    assert_eq!(
        zavora_xlsx::utility::parse_range_ref("B2").unwrap(),
        (1, 1, 1, 1)
    );
    assert_eq!(
        zavora_xlsx::utility::parse_range_ref("C3:A1").unwrap(),
        (0, 0, 2, 2)
    );
}

#[test]
fn the_prefix_check_catches_what_excel_repairs() {
    // The data-bar rule written before the fix: an x14 element with no x14 declaration.
    let old = br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cfRule><extLst><ext uri="{B025F937-C7B1-47D3-B67F-A62EFF666E3E}"><x14:dataBar gradient="0"/></ext></extLst></cfRule></worksheet>"#;
    assert_eq!(
        undeclared_prefixes(old),
        vec!["element x14:dataBar: prefix x14".to_string()]
    );
    let ignorable = br#"<a xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="x14ac"/>"#;
    assert_eq!(
        undeclared_prefixes(ignorable),
        vec!["mc:Ignorable names undeclared x14ac".to_string()]
    );
}

#[test]
fn notes_and_form_controls_share_the_sheet_drawing() {
    let mut wb = Workbook::new();
    let ws = wb.worksheet(0).unwrap();
    ws.add_comment(0, 0, "a note");
    ws.add_form_control(2, 2, FormControl::checkbox_with_link("A & B <ok>", "$D$1"));
    let bytes = wb.save_to_buffer().unwrap();
    let vml = text(&parts(&bytes), "xl/drawings/vmlDrawing1.vml");
    assert!(vml.contains("ObjectType=\"Note\""));
    assert!(vml.contains("ObjectType=\"Checkbox\""));
    assert!(vml.contains("<div>A &amp; B &lt;ok&gt;</div>"));
    assert_valid_package(&bytes);
}

#[test]
fn control_characters_do_not_break_the_xml() {
    let mut wb = Workbook::new();
    wb.worksheet(0)
        .unwrap()
        .write(0, 0, "bell\u{7}tab\tend")
        .unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let sst = text(&parts(&bytes), "xl/sharedStrings.xml");
    assert!(sst.contains("bell_x0007_tab\tend"));
    assert_valid_package(&bytes);
}

#[test]
fn a_range_format_reaches_cells_not_yet_written() {
    let mut wb = Workbook::new();
    wb.worksheet(0)
        .unwrap()
        .set_range_format(
            1,
            1,
            2,
            2,
            &zavora_xlsx::Format::new().background_color("#FFFF00"),
        )
        .unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let sheet = text(&parts(&bytes), "xl/worksheets/sheet1.xml");
    for cell in ["B2", "C2", "B3", "C3"] {
        assert!(
            sheet.contains(&format!("<c r=\"{cell}\" s=\"")),
            "{cell} lost its format: {sheet}"
        );
    }
}

#[test]
fn rewriting_a_formatted_cell_keeps_its_format() {
    let mut wb = Workbook::new();
    let ws = wb.worksheet(0).unwrap();
    ws.write_with_format(0, 0, 1.0, &zavora_xlsx::Format::new().bold())
        .unwrap();
    ws.set_range_format(0, 1, 0, 2, &zavora_xlsx::Format::new().italic())
        .unwrap();
    let bytes = wb.save_to_buffer().unwrap();

    // Written cells keep their formats, and so does the blank C1 of the edited sheet.
    let mut wb = Workbook::open_from_buffer(&bytes).unwrap();
    let ws = wb.worksheet(0).unwrap();
    ws.write(0, 0, 2.0).unwrap();
    ws.write(0, 1, "text").unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let mut wb = Workbook::open_from_buffer(&bytes).unwrap();
    let ws = wb.worksheet(0).unwrap();
    assert!(ws.cell_format(0, 0).unwrap().is_bold());
    assert!(ws.cell_format(0, 1).unwrap().is_italic());
    assert!(ws.cell_format(0, 2).unwrap().is_italic());
}
