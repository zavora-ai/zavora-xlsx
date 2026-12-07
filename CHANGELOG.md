# Changelog

All notable changes to zavora-xlsx will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] — Unreleased

### Security

- Upgrade `zip` from 2 to 9 (9.9.0 at release), clearing RUSTSEC-2026-0367, -0368, -0369,
  -0429, -0545, -0546, -0547 and -0548. `zip` releases before 9.0.5 are affected by
  CVE-2026-115905 (critical), and releases before 9.0.0 by CVE-2026-115907,
  CVE-2026-115908 and CVE-2026-115909 (high). Only the `deflate-flate2-zlib-rs` codec is
  enabled.
- Bound decompression per workbook: one part may decompress to at most 200 MiB and all
  parts of one workbook to at most 1 GiB, measured on the bytes produced rather than the
  sizes the archive declares. A part whose header overstates its size no longer reserves
  that much memory.
- Cell references past column `XFD` or row 1048576, and zero row, column and page-break
  indices, no longer overflow: debug builds panicked and release builds wrapped them onto
  other cells. `utility::parse_cell_ref` and `utility::parse_range_ref` return an error for
  such references instead.
- `cffi`: `zavora_buffer_free` frees the buffer with the layout it was allocated with.

### Added

- `Workbook::save_to_buffer_with_content_type` is public, so a caller can choose the package
  type (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`) and write the bytes itself.
- `Workbook::recalculate_report` returns a `RecalcReport`: how many formulas were computed, and
  each formula left without a result (`NotComputed`: sheet, cell, reason), circular references
  included.
- `workbook::validate_defined_name` checks a name against Excel's rules;
  `worksheet::ignored_error_attribute` maps an error kind to its `ignoredError` attribute.
- Formula engine: `CellContext::sheet_index` (default `None`), `resolve_cell`, `resolve_area`
  and `Area`, `recalculate_except` with `RecalcOutcome`, `MutableCellContext::clear_result`,
  `DependencyGraph::build_from_formulas_with`, `topological_order_partial` and `has_node`, and
  `functions::is_supported`.
- `rel_writer::write_workbook_rels_with_extras`.

### Changed

- **Breaking:** `Error::Zip` now carries `zip` 9's `ZipError`.
- **Breaking:** `formula_engine::Token` and `AstNode` gain a `Name` variant for defined names,
  which were tokenized as cell `A1`.
- A sheet-qualified reference evaluates on the sheet it names; a `CellContext` that resolves no
  sheet names (the default) gives `#REF!` instead of reading the formula's own sheet.
- `formula_engine::recalculate` evaluates every formula outside a circular reference before
  returning `CircularRefError`, and `Workbook::recalculate` delegates to
  `recalculate_report`, so cross-sheet references, defined names and text results are computed.
- `utility::parse_range_ref` accepts a single cell (`B2` is `B2:B2`) and corners in either order.
- Defined names are stored without a leading `=` (`define_name`, `define_name_scoped`,
  `add_named_range`, `update_named_range`, and on save); `add_named_range` refuses invalid names,
  empty formulas and duplicates compared case-insensitively.
- `Worksheet::cell_format` returns formats set in this session before they are saved.
- Opening a workbook for editing now returns `Error::Zip` when an entry's name
  cannot be decoded, instead of leaving that part out of the next save. On the
  read path such an entry is skipped.
- `atoi_simd` 0.18; `calamine` 0.39 (dev-dependency). `quick-xml` stays on 0.41: 0.42 moves
  its API from bytes to `str` and changes UTF-8 and encoding handling, which needs its own
  release.
- `zavora-xlsx-cli` 0.1.2 depends on zavora-xlsx 0.2.

### Fixed

Parts Microsoft Excel repaired or removed on open:

- A data bar wrote `<x14:dataBar>` in its rule without declaring `x14`; Excel replaced the
  sheet, losing its data. Data bars are written the Excel 2010 way: an `x14:id` in the rule and
  an `x14:cfRule` in the sheet's `extLst`, each `ext` declaring its prefixes. Sparklines share
  that `extLst`.
- A chart sheet's drawing was numbered from the count of worksheets with drawings, so with a
  drawing on any sheet but the first, two parts had the same name and the save failed. Chart
  sheet drawings are numbered after all worksheets.
- Pivot tables on more than one sheet wrote the same part names; with a chart sheet, a pivot
  table's `cacheId` did not match the workbook's. Pivot parts are numbered across the workbook.
- A defined name stored with a leading `=` was removed by Excel.
- Histograms used a `histogram` layout Excel does not have, and binning children it does not
  accept (`binWidth`, both children at once); they are `clusteredColumn` series with
  `binSize` or `binCount`, and a Pareto chart adds a `paretoLine` series on a percentage axis.
- Map charts wrote `cx:geoProjection` and `cx:level` elements; the projection and region type
  are attributes of `cx:geography`.
- Chart gradient stop positions above 1.0 were written past 100%; they are clamped.
- `ignoredErrors` was written after `extLst` and used the attribute name it was given; it is
  written before the drawing, with Excel's attribute name, and unknown kinds are dropped.
- A sheet with form controls and no comments pointed at a comments part that did not exist.
- A sheet with both notes and form controls lost its form controls: a sheet has one legacy
  drawing, and it now holds both kinds of shape.
- Form-control text, cell links and macro names were written into VML unescaped, so a `&` or
  `<` made the drawing malformed.
- Control characters XML 1.0 does not allow (`U+0000`–`U+001F` apart from tab, line feed and
  carriage return) are written the way Excel writes them (`_x0007_`); they made the part
  malformed.
- Connections, custom XML parts and custom document properties were written without the
  relationships that make Excel read them; a connection lacked the required
  `refreshedVersion`, and custom XML item ids were not GUIDs.

Formula results:

- Defined names and sheet-qualified references resolve to their own cells, so
  `=SUM(Amounts)` and `=Sheet1!B2` no longer cache the value of the formula sheet's `A1`/`B2`,
  and cross-sheet `SUMIF`s no longer form a false circular reference that left every formula
  at 0.
- A formula without a known result is written without `<v>`; it was written as 0. Formulas the
  engine cannot compute, and those depending on them or on a circular reference, get no
  result; a result given with `write_formula_with_result` is kept.
- Text, boolean and error results are cached with their type (`t="str"`, `t="b"`, `t="e"`); a
  text result replaced the formula with a constant.
- Formulas that reference no cell (`=PI()*2`) are computed; they were never evaluated.
- Strings were read as empty after a save, which also emptied text criteria in the next
  recalculation.

Formats:

- A range format reached only the cells that held a value when the workbook was saved, so a
  fill or border on cells not yet written was lost. The empty cells of a range up to 100,000
  cells are formatted too.
- `Worksheet::cell_format` returned nothing for a format set in this session once the workbook
  was saved.
- Writing a value into a formatted cell reset its format: `write`, `write_formula` and the other
  writers keep the cell's format unless one is given.
- An opened sheet dropped its formatted empty cells (`<c r="B2" s="3"/>`), so editing any cell
  of the sheet removed borders and fills from its blank cells.
- A text conditional format's formula referred to `A1` instead of its range's first cell, did
  not double quotes in the text, and counted the text's length in bytes.

Earlier fixes:

- A worksheet's relationships (hyperlinks, comments, drawings, tables) are read from the
  relationships part of the sheet's own part, not from the part numbered by its position.
  Workbooks whose sheet parts are not numbered in sheet order attached them to the wrong
  sheet, and saving such a workbook wrote dangling relationships.
- Saving an opened workbook keeps the relationships of sheets that were not edited, so a
  table, hyperlink or drawing on an untouched sheet no longer dangles after a round trip.
- Tests that write to `output/` or `target/` create the directory first, so the
  suite passes on a clean checkout and with `CARGO_TARGET_DIR` set elsewhere.

## [0.1.2] — 2026-08-25

### Fixed

- Preserve edits to cells that already contained a parsed value when saving an
  opened workbook.
- Preserve workbook formatting and chart placement across read-edit-save
  round trips.
- Upgrade the XML parser and Python bindings to patched releases, including
  correct handling of entity-reference events introduced by `quick-xml` 0.41.

### Added

- Expose parsed chart metadata and frozen-pane locations to callers.

## [0.1.1] — 2025-04-22

### Added

- `Workbook::recalculate()` — evaluate all formula cells across all worksheets using the built-in formula engine. Builds a dependency graph, detects circular references, evaluates in topological order, and re-evaluates volatile functions (`RAND`, `NOW`, `TODAY`, `INDIRECT`) and their dependents. Returns the number of cells evaluated.
- `examples/formula_recalculate.rs` — demonstrates building a financial model with formulas and recalculating programmatically.

## [0.1.0] — 2025-04-22

Initial public release.

### Core library

#### Writing
- Create workbooks with `Workbook::new()`, save to file or buffer
- Cell types: string, number, boolean, formula (regular, array, dynamic), date/time, rich text
- Batch writing: `write_row`, `write_column`
- Formatted empty cells (`write_blank`), clear cells
- Merge ranges with text and formatting

#### Reading
- Open files: `open`, `open_readonly`, `open_from_buffer`, `open_readonly_from_buffer`
- Read cell values via `CellValue` enum (String, Number, Bool, DateTime, Formula, Error, RichText, Empty)
- Read metadata: sheet names, visibility, merge ranges, column widths, row heights, freeze panes
- Read formatting: `cell_format()` returns parsed `Format` with font, borders, alignment, number format
- Read charts, tables, comments, sparklines, conditional formats, validations, hyperlinks, slicers, timelines
- Streaming reader (`StreamingReader`) for large files — SAX-style row-by-row iteration
- Extract embedded images via `Workbook::pictures()`

#### Formatting
- Font: bold, italic, underline (Single/Double), strikethrough, size, name, color
- Background/foreground colors, 18 pattern fills, gradient fills with multi-stop support
- Borders: all sides, individual sides, individual side colors, diagonal borders (up/down/both)
- Alignment: 5 horizontal + 3 vertical modes, text wrap, shrink to fit, indent, rotation
- Number formats (Excel format strings), cell lock/unlock, formula hidden, quote prefix
- Theme colors with tint adjustment, named cell styles
- Text effects: shadow, outline, emboss, engrave

#### Charts
- 10 standard types: Column, Bar, Line, Pie, Scatter, Area, Doughnut, Radar, Stock, Bubble
- 7 3D types: Column3D, Bar3D, Line3D, Pie3D, Area3D, Surface, WireframeSurface
- 7 ChartEx types (Excel 2016+): Waterfall, Funnel, Sunburst, Histogram, BoxWhisker, Map, Treemap
- Series: values, categories, name, color, point colors, data labels, markers, line width, dash style, gradient, error bars
- Trendlines: Linear, Exponential, Polynomial, Power, Logarithmic, MovingAverage
- Combo charts with chart type override per series and secondary axis
- Chart configuration: title, axis names, legend position, size, data table, axis min/max/log/reverse
- 3D view settings, chart styles (1–48), axis formatting, plot area formatting
- Pivot charts, chart sheets, drop lines, high-low lines
- Accessibility: alt text for charts, images, tables

#### Tables
- Table with columns, 60+ built-in styles (Light/Medium/Dark), custom table styles
- Total row with aggregation functions (sum, count, average, min, max, etc.)
- Autofilter with column criteria, advanced filters (Top10, DateFilter, CustomFilter)
- Sort state with ascending/descending direction
- Table name, alt text

#### Conditional formatting
- 11 rule types: cell value, 2-color scale, 3-color scale, data bars (solid + gradient), icon sets, formula, top/bottom N, text rules, duplicates, uniques, above/below average, date occurring
- All rules support DXF formatting

#### Data validation
- 7 rule types: list, list range, whole number, decimal, date range, text length, custom formula
- Input messages, error messages with Stop/Warning/Information styles

#### Images
- PNG and JPEG with auto dimension detection
- Resize by pixel or scale factor
- Alt text for accessibility

#### Pivot tables
- Row, column, value, and filter fields
- 11 aggregation functions
- Calculated fields and calculated items
- Date grouping (years, quarters, months, days) and numeric range grouping
- Styles, layout modes (Compact, Outline, Tabular), subtotal control, grand totals

#### Sparklines
- Line, Column, Win/Loss types with optional color

#### Other features
- Streaming write mode (`StreamingWorkbook`) for 100K+ rows with constant memory
- Edit mode: open → modify → save with VBA/macro passthrough
- Insert/remove rows and columns with automatic formula reference shifting
- Row/column grouping (outline levels), hidden rows/columns
- Print settings: orientation, paper size, margins, headers/footers, page breaks, repeat rows/columns, print area, scale, fit-to-page
- Sheet and workbook protection with password hashing, unprotect ranges, per-feature flags
- Defined names (workbook and sheet scoped) with CRUD operations
- Document properties (core + custom), custom XML parts
- Comments (legacy + threaded), hyperlinks (external + internal)
- Form controls: checkbox, dropdown, button, spinner
- Drawing shapes: rectangle, rounded rectangle, ellipse, triangle, diamond, arrow, callout, text box
- Slicers and timelines for tables and pivot tables
- CSV/TSV export with configurable delimiter, quote, line ending, date format
- Formula engine: tokenizer, parser, evaluator with 60+ functions (math, text, date, lookup, logical, statistical)
- Freeze panes, zoom, hide gridlines/headings, right-to-left, tab colors, active sheet, selection

#### Feature flags
- `serde-support` — serialize/deserialize structs to rows via serde
- `async-tokio` — async file I/O via tokio
- `mmap` — memory-mapped reading via memmap2
- `wasm` — WASM target support
- `cffi` — C FFI bindings

### Ecosystem crates

#### zavora-xlsx-derive v0.1.0
- `#[derive(ExcelRow)]` proc macro generating `ExcelRowWriter` and `ExcelRowReader` implementations
- Attributes: `#[excel(header = "...")]`, `#[excel(format = "...")]`, `#[excel(skip)]`
- Supports String, numeric types, bool, `Option<T>`
- Column-order-independent reading via header name matching
- Compile-time validation with descriptive error messages

#### zavora-xlsx-cli v0.1.0
- `inspect` — display sheet names, dimensions, document properties
- `export` — export worksheet to CSV/TSV with configurable delimiter, sheet selection, date format
- `convert` — convert between xlsx, xlsm, and CSV formats with automatic type detection

#### zavora-xlsx-node v0.1.0
- Node.js native addon via napi-rs
- Classes: Workbook, Worksheet, Format, Chart, Table
- Cell read/write with proper CellValue → JS type mapping
- Chainable Format builder, 8 chart types, table configuration
- CSV export, document properties, layout methods

#### zavora-xlsx-python v0.1.0
- Python extension module via PyO3 + maturin
- Classes: Workbook, Worksheet, Format, Chart, Table
- Idiomatic Python API: snake_case, dict-based properties/options, bytes I/O
- Error mapping: Io→OSError, SheetNotFound→IndexError, InvalidData→ValueError
- Chainable Format builder via PyRefMut pattern

[0.1.1]: https://github.com/zavora-ai/zavora-xlsx/releases/tag/v0.1.1
[0.1.2]: https://github.com/zavora-ai/zavora-xlsx/compare/v0.1.1...v0.1.2
[0.1.0]: https://github.com/zavora-ai/zavora-xlsx/releases/tag/v0.1.0
