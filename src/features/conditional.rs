use crate::format::Format;
use crate::utility::{ColNum, RowNum};

/// Namespace of the Excel 2010 (`x14`) spreadsheet extensions.
pub(crate) const X14_NS: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";

/// Namespace of the `xm` elements (`xm:f`, `xm:sqref`) inside `x14` extensions.
pub(crate) const XM_NS: &str = "http://schemas.microsoft.com/office/excel/2006/main";

/// Where a rule is being written: the range it covers and, for a rule with an Excel 2010
/// extension, the id that ties the `cfRule` to its `x14:cfRule`.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct CfRuleContext<'a> {
    /// The top-left cell of the rule's range, e.g. `B2`; relative references in the rule's
    /// formula are relative to it.
    pub top_left: &'a str,
    /// The `{GUID}` linking the rule to its `x14:cfRule`, when the rule has one.
    pub ext_id: Option<&'a str>,
}

/// Trait for all conditional format types.
pub trait ConditionalFormat: Send + Sync {
    fn cf_type(&self) -> &str;
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    );
    fn dxf_format(&self) -> Option<&Format> {
        None
    }

    /// Writes the rule knowing its range and extension id. The default ignores both.
    #[doc(hidden)]
    fn write_rule_in(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
        _ctx: &CfRuleContext<'_>,
    ) {
        self.write_rule(w, priority, dxf_id);
    }

    /// Whether the rule has an Excel 2010 `x14:cfRule` in the worksheet's extension list.
    #[doc(hidden)]
    fn has_x14_rule(&self) -> bool {
        false
    }

    /// Writes the rule's `x14:cfRule` (inside `x14:conditionalFormatting`). Only called when
    /// [`ConditionalFormat::has_x14_rule`] is true; the `x14` prefix is declared by the caller.
    #[doc(hidden)]
    fn write_x14_rule(&self, _w: &mut crate::xml::xml_writer::XmlWriter, _id: &str) {}
}

#[derive(Debug, Clone, Copy)]
pub enum CfOperator {
    GreaterThan,
    LessThan,
    Between,
    EqualTo,
    NotEqualTo,
    GreaterThanOrEqual,
    LessThanOrEqual,
}

impl CfOperator {
    pub fn xml_str(&self) -> &str {
        match self {
            CfOperator::GreaterThan => "greaterThan",
            CfOperator::LessThan => "lessThan",
            CfOperator::Between => "between",
            CfOperator::EqualTo => "equal",
            CfOperator::NotEqualTo => "notEqual",
            CfOperator::GreaterThanOrEqual => "greaterThanOrEqual",
            CfOperator::LessThanOrEqual => "lessThanOrEqual",
        }
    }
}

// ── Cell Value Rule ──

#[derive(Debug, Clone)]
pub struct ConditionalFormatCell {
    pub(crate) operator: CfOperator,
    pub(crate) value: f64,
    pub(crate) value2: Option<f64>,
    pub(crate) format: Option<Format>,
}

impl ConditionalFormatCell {
    pub fn new(op: CfOperator, value: f64) -> Self {
        Self {
            operator: op,
            value,
            value2: None,
            format: None,
        }
    }
    pub fn set_value2(&mut self, v: f64) -> &mut Self {
        self.value2 = Some(v);
        self
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormat for ConditionalFormatCell {
    fn cf_type(&self) -> &str {
        "cellIs"
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let mut attrs: Vec<(&str, &str)> = vec![
            ("type", "cellIs"),
            ("priority", &p),
            ("operator", self.operator.xml_str()),
        ];
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        w.start_tag("cfRule", &attrs);
        w.text_element("formula", &[], &self.value.to_string());
        if let Some(v2) = self.value2 {
            w.text_element("formula", &[], &v2.to_string());
        }
        w.end_tag("cfRule");
    }
}

// ── 2-Color Scale ──

#[derive(Debug, Clone)]
pub struct ConditionalFormat2ColorScale {
    pub(crate) min_color: [u8; 3],
    pub(crate) max_color: [u8; 3],
}

impl ConditionalFormat2ColorScale {
    pub fn new(min: impl crate::format::IntoColor, max: impl crate::format::IntoColor) -> Self {
        Self {
            min_color: min.into_color().to_rgb(),
            max_color: max.into_color().to_rgb(),
        }
    }
}

impl ConditionalFormat for ConditionalFormat2ColorScale {
    fn cf_type(&self) -> &str {
        "colorScale"
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        _dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        w.start_tag("cfRule", &[("type", "colorScale"), ("priority", &p)]);
        w.start_tag("colorScale", &[]);
        w.empty_tag("cfvo", &[("type", "min")]);
        w.empty_tag("cfvo", &[("type", "max")]);
        let min_hex = format!(
            "FF{:02X}{:02X}{:02X}",
            self.min_color[0], self.min_color[1], self.min_color[2]
        );
        let max_hex = format!(
            "FF{:02X}{:02X}{:02X}",
            self.max_color[0], self.max_color[1], self.max_color[2]
        );
        w.empty_tag("color", &[("rgb", &min_hex)]);
        w.empty_tag("color", &[("rgb", &max_hex)]);
        w.end_tag("colorScale");
        w.end_tag("cfRule");
    }
}

// ── 3-Color Scale ──

#[derive(Debug, Clone)]
pub struct ConditionalFormat3ColorScale {
    pub(crate) min_color: [u8; 3],
    pub(crate) mid_color: [u8; 3],
    pub(crate) max_color: [u8; 3],
}

impl ConditionalFormat3ColorScale {
    pub fn new(
        min: impl crate::format::IntoColor,
        mid: impl crate::format::IntoColor,
        max: impl crate::format::IntoColor,
    ) -> Self {
        Self {
            min_color: min.into_color().to_rgb(),
            mid_color: mid.into_color().to_rgb(),
            max_color: max.into_color().to_rgb(),
        }
    }
}

impl ConditionalFormat for ConditionalFormat3ColorScale {
    fn cf_type(&self) -> &str {
        "colorScale"
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        _dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        w.start_tag("cfRule", &[("type", "colorScale"), ("priority", &p)]);
        w.start_tag("colorScale", &[]);
        w.empty_tag("cfvo", &[("type", "min")]);
        w.empty_tag("cfvo", &[("type", "percentile"), ("val", "50")]);
        w.empty_tag("cfvo", &[("type", "max")]);
        let c = |rgb: [u8; 3]| format!("FF{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
        let min_h = c(self.min_color);
        let mid_h = c(self.mid_color);
        let max_h = c(self.max_color);
        w.empty_tag("color", &[("rgb", &min_h)]);
        w.empty_tag("color", &[("rgb", &mid_h)]);
        w.empty_tag("color", &[("rgb", &max_h)]);
        w.end_tag("colorScale");
        w.end_tag("cfRule");
    }
}

// ── Data Bar ──

#[derive(Debug, Clone)]
pub struct ConditionalFormatDataBar {
    pub(crate) color: [u8; 3],
    pub(crate) gradient: bool,
}

impl ConditionalFormatDataBar {
    pub fn new(color: impl crate::format::IntoColor) -> Self {
        Self {
            color: color.into_color().to_rgb(),
            gradient: false,
        }
    }

    pub fn set_gradient(&mut self, v: bool) -> &mut Self {
        self.gradient = v;
        self
    }
}

impl ConditionalFormatDataBar {
    fn write_main_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        ext_id: Option<&str>,
    ) {
        let p = priority.to_string();
        w.start_tag("cfRule", &[("type", "dataBar"), ("priority", &p)]);
        w.start_tag("dataBar", &[]);
        w.empty_tag("cfvo", &[("type", "min")]);
        w.empty_tag("cfvo", &[("type", "max")]);
        let hex = format!(
            "FF{:02X}{:02X}{:02X}",
            self.color[0], self.color[1], self.color[2]
        );
        w.empty_tag("color", &[("rgb", &hex)]);
        w.end_tag("dataBar");
        // Solid fill and the other Excel 2010 bar settings live in the worksheet's extension
        // list; the rule carries only the id of that x14:cfRule.
        if let Some(id) = ext_id {
            w.start_tag("extLst", &[]);
            w.start_tag(
                "ext",
                &[
                    ("xmlns:x14", X14_NS),
                    ("uri", "{B025F937-C7B1-47D3-B67F-A62EFF666E3E}"),
                ],
            );
            w.text_element("x14:id", &[], id);
            w.end_tag("ext");
            w.end_tag("extLst");
        }
        w.end_tag("cfRule");
    }
}

impl ConditionalFormat for ConditionalFormatDataBar {
    fn cf_type(&self) -> &str {
        "dataBar"
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        _dxf_id: Option<u32>,
    ) {
        self.write_main_rule(w, priority, None);
    }
    fn write_rule_in(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        _dxf_id: Option<u32>,
        ctx: &CfRuleContext<'_>,
    ) {
        self.write_main_rule(w, priority, ctx.ext_id);
    }
    fn has_x14_rule(&self) -> bool {
        true
    }
    fn write_x14_rule(&self, w: &mut crate::xml::xml_writer::XmlWriter, id: &str) {
        w.start_tag("x14:cfRule", &[("type", "dataBar"), ("id", id)]);
        let mut attrs: Vec<(&str, &str)> = vec![("minLength", "0"), ("maxLength", "100")];
        if !self.gradient {
            attrs.push(("gradient", "0"));
        }
        w.start_tag("x14:dataBar", &attrs);
        w.empty_tag("x14:cfvo", &[("type", "autoMin")]);
        w.empty_tag("x14:cfvo", &[("type", "autoMax")]);
        w.empty_tag("x14:negativeFillColor", &[("rgb", "FFFF0000")]);
        w.empty_tag("x14:axisColor", &[("rgb", "FF000000")]);
        w.end_tag("x14:dataBar");
        w.end_tag("x14:cfRule");
    }
}

// ── Icon Set ──

#[derive(Debug, Clone, Copy)]
pub enum IconSetType {
    ThreeArrows,
    ThreeTrafficLights,
    ThreeSymbols,
    FourArrows,
    FiveArrows,
}

impl IconSetType {
    pub fn xml_str(&self) -> &str {
        match self {
            IconSetType::ThreeArrows => "3Arrows",
            IconSetType::ThreeTrafficLights => "3TrafficLights",
            IconSetType::ThreeSymbols => "3Symbols",
            IconSetType::FourArrows => "4Arrows",
            IconSetType::FiveArrows => "5Arrows",
        }
    }
    fn count(&self) -> usize {
        match self {
            IconSetType::ThreeArrows
            | IconSetType::ThreeTrafficLights
            | IconSetType::ThreeSymbols => 3,
            IconSetType::FourArrows => 4,
            IconSetType::FiveArrows => 5,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConditionalFormatIconSet {
    pub(crate) icon_type: IconSetType,
}

impl ConditionalFormatIconSet {
    pub fn new(icon_type: IconSetType) -> Self {
        Self { icon_type }
    }
}

impl ConditionalFormat for ConditionalFormatIconSet {
    fn cf_type(&self) -> &str {
        "iconSet"
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        _dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        w.start_tag("cfRule", &[("type", "iconSet"), ("priority", &p)]);
        w.start_tag("iconSet", &[("iconSet", self.icon_type.xml_str())]);
        let n = self.icon_type.count();
        for i in 0..n {
            if i == 0 {
                w.empty_tag("cfvo", &[("type", "percent"), ("val", "0")]);
            } else {
                let pct = (100 * i / n).to_string();
                w.empty_tag("cfvo", &[("type", "percent"), ("val", &pct)]);
            }
        }
        w.end_tag("iconSet");
        w.end_tag("cfRule");
    }
}

// ══════════════════════════════════════════════════════════════
// Phase 6 Sprint 2 — 6 new CF types
// ══════════════════════════════════════════════════════════════

// ── Formula-Based CF ──

#[derive(Debug, Clone)]
pub struct ConditionalFormatFormula {
    pub(crate) formula: String,
    pub(crate) format: Option<Format>,
}

impl ConditionalFormatFormula {
    pub fn new(formula: &str) -> Self {
        Self {
            formula: formula.into(),
            format: None,
        }
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormat for ConditionalFormatFormula {
    fn cf_type(&self) -> &str {
        "expression"
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let mut attrs: Vec<(&str, &str)> = vec![("type", "expression"), ("priority", &p)];
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        w.start_tag("cfRule", &attrs);
        w.text_element("formula", &[], &self.formula);
        w.end_tag("cfRule");
    }
}

// ── Top/Bottom N CF ──

#[derive(Debug, Clone, Copy)]
pub enum TopBottomType {
    Top,
    Bottom,
    TopPercent,
    BottomPercent,
}

#[derive(Debug, Clone)]
pub struct ConditionalFormatTopBottom {
    pub(crate) kind: TopBottomType,
    pub(crate) rank: u32,
    pub(crate) format: Option<Format>,
}

impl ConditionalFormatTopBottom {
    pub fn new(kind: TopBottomType, rank: u32) -> Self {
        Self {
            kind,
            rank,
            format: None,
        }
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormat for ConditionalFormatTopBottom {
    fn cf_type(&self) -> &str {
        "top10"
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        let r = self.rank.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let bottom = matches!(
            self.kind,
            TopBottomType::Bottom | TopBottomType::BottomPercent
        );
        let percent = matches!(
            self.kind,
            TopBottomType::TopPercent | TopBottomType::BottomPercent
        );
        let mut attrs: Vec<(&str, &str)> = vec![("type", "top10"), ("priority", &p), ("rank", &r)];
        if bottom {
            attrs.push(("bottom", "1"));
        }
        if percent {
            attrs.push(("percent", "1"));
        }
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        w.start_tag("cfRule", &attrs);
        w.end_tag("cfRule");
    }
}

// ── Text Contains / Begins / Ends CF ──

#[derive(Debug, Clone, Copy)]
pub enum TextOperator {
    Contains,
    NotContains,
    BeginsWith,
    EndsWith,
}

#[derive(Debug, Clone)]
pub struct ConditionalFormatText {
    pub(crate) operator: TextOperator,
    pub(crate) text: String,
    pub(crate) format: Option<Format>,
}

impl ConditionalFormatText {
    pub fn new(op: TextOperator, text: &str) -> Self {
        Self {
            operator: op,
            text: text.into(),
            format: None,
        }
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormatText {
    fn write_text_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
        cell: &str,
    ) {
        let p = priority.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let cf_type = self.cf_type();
        let mut attrs: Vec<(&str, &str)> =
            vec![("type", cf_type), ("priority", &p), ("text", &self.text)];
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        let op_str = match self.operator {
            TextOperator::Contains => "containsText",
            TextOperator::NotContains => "notContains",
            TextOperator::BeginsWith => "beginsWith",
            TextOperator::EndsWith => "endsWith",
        };
        attrs.push(("operator", op_str));
        w.start_tag("cfRule", &attrs);
        // Excel evaluates the formula for the range's top-left cell and shifts it for the rest.
        let quoted = self.text.replace('"', "\"\"");
        let len = self.text.chars().count();
        let formula = match self.operator {
            TextOperator::Contains => format!("NOT(ISERROR(SEARCH(\"{quoted}\",{cell})))"),
            TextOperator::NotContains => format!("ISERROR(SEARCH(\"{quoted}\",{cell}))"),
            TextOperator::BeginsWith => format!("LEFT({cell},{len})=\"{quoted}\""),
            TextOperator::EndsWith => format!("RIGHT({cell},{len})=\"{quoted}\""),
        };
        w.text_element("formula", &[], &formula);
        w.end_tag("cfRule");
    }
}

impl ConditionalFormat for ConditionalFormatText {
    fn cf_type(&self) -> &str {
        match self.operator {
            TextOperator::Contains => "containsText",
            TextOperator::NotContains => "notContainsText",
            TextOperator::BeginsWith => "beginsWith",
            TextOperator::EndsWith => "endsWith",
        }
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        self.write_text_rule(w, priority, dxf_id, "A1");
    }
    fn write_rule_in(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
        ctx: &CfRuleContext<'_>,
    ) {
        self.write_text_rule(w, priority, dxf_id, ctx.top_left);
    }
}

// ── Duplicate / Unique Values CF ──

#[derive(Debug, Clone)]
pub struct ConditionalFormatDuplicate {
    pub(crate) format: Option<Format>,
}

impl Default for ConditionalFormatDuplicate {
    fn default() -> Self {
        Self::new()
    }
}

impl ConditionalFormatDuplicate {
    pub fn new() -> Self {
        Self { format: None }
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormat for ConditionalFormatDuplicate {
    fn cf_type(&self) -> &str {
        "duplicateValues"
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let mut attrs: Vec<(&str, &str)> = vec![("type", "duplicateValues"), ("priority", &p)];
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        w.start_tag("cfRule", &attrs);
        w.end_tag("cfRule");
    }
}

#[derive(Debug, Clone)]
pub struct ConditionalFormatUnique {
    pub(crate) format: Option<Format>,
}

impl Default for ConditionalFormatUnique {
    fn default() -> Self {
        Self::new()
    }
}

impl ConditionalFormatUnique {
    pub fn new() -> Self {
        Self { format: None }
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormat for ConditionalFormatUnique {
    fn cf_type(&self) -> &str {
        "uniqueValues"
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let mut attrs: Vec<(&str, &str)> = vec![("type", "uniqueValues"), ("priority", &p)];
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        w.start_tag("cfRule", &attrs);
        w.end_tag("cfRule");
    }
}

// ── Above/Below Average CF ──

#[derive(Debug, Clone, Copy)]
pub enum AverageType {
    Above,
    Below,
    AboveOrEqual,
    BelowOrEqual,
}

#[derive(Debug, Clone)]
pub struct ConditionalFormatAverage {
    pub(crate) kind: AverageType,
    pub(crate) format: Option<Format>,
}

impl ConditionalFormatAverage {
    pub fn new(kind: AverageType) -> Self {
        Self { kind, format: None }
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormat for ConditionalFormatAverage {
    fn cf_type(&self) -> &str {
        "aboveAverage"
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let mut attrs: Vec<(&str, &str)> = vec![("type", "aboveAverage"), ("priority", &p)];
        match self.kind {
            AverageType::Below => {
                attrs.push(("aboveAverage", "0"));
            }
            AverageType::AboveOrEqual => {
                attrs.push(("equalAverage", "1"));
            }
            AverageType::BelowOrEqual => {
                attrs.push(("aboveAverage", "0"));
                attrs.push(("equalAverage", "1"));
            }
            AverageType::Above => {} // default
        }
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        w.start_tag("cfRule", &attrs);
        w.end_tag("cfRule");
    }
}

// ── Date Occurring CF ──

#[derive(Debug, Clone, Copy)]
pub enum DateOccurring {
    Yesterday,
    Today,
    Tomorrow,
    Last7Days,
    ThisWeek,
    LastWeek,
    NextWeek,
    ThisMonth,
    LastMonth,
    NextMonth,
}

impl DateOccurring {
    pub fn xml_str(&self) -> &str {
        match self {
            DateOccurring::Yesterday => "yesterday",
            DateOccurring::Today => "today",
            DateOccurring::Tomorrow => "tomorrow",
            DateOccurring::Last7Days => "last7Days",
            DateOccurring::ThisWeek => "thisWeek",
            DateOccurring::LastWeek => "lastWeek",
            DateOccurring::NextWeek => "nextWeek",
            DateOccurring::ThisMonth => "thisMonth",
            DateOccurring::LastMonth => "lastMonth",
            DateOccurring::NextMonth => "nextMonth",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConditionalFormatDate {
    pub(crate) period: DateOccurring,
    pub(crate) format: Option<Format>,
}

impl ConditionalFormatDate {
    pub fn new(period: DateOccurring) -> Self {
        Self {
            period,
            format: None,
        }
    }
    pub fn set_format(&mut self, f: &Format) -> &mut Self {
        self.format = Some(f.clone());
        self
    }
}

impl ConditionalFormat for ConditionalFormatDate {
    fn cf_type(&self) -> &str {
        "timePeriod"
    }
    fn dxf_format(&self) -> Option<&Format> {
        self.format.as_ref()
    }
    fn write_rule(
        &self,
        w: &mut crate::xml::xml_writer::XmlWriter,
        priority: u32,
        dxf_id: Option<u32>,
    ) {
        let p = priority.to_string();
        let d = dxf_id.map(|id| id.to_string());
        let tp = self.period.xml_str();
        let mut attrs: Vec<(&str, &str)> =
            vec![("type", "timePeriod"), ("priority", &p), ("timePeriod", tp)];
        if let Some(ref ds) = d {
            attrs.push(("dxfId", ds));
        }
        w.start_tag("cfRule", &attrs);
        w.end_tag("cfRule");
    }
}

// ══════════════════════════════════════════════════════════════

/// Stored conditional format with range info.
pub struct StoredCf {
    pub range: (RowNum, ColNum, RowNum, ColNum),
    pub rule: Box<dyn ConditionalFormat>,
    pub dxf_id: Option<u32>,
}
