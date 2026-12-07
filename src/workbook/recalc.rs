// Workbook recalculation: which formulas the engine can compute, and the report of the rest.

use std::collections::{HashMap, HashSet};

use super::{DefinedNameScope, Workbook, WorkbookCellContext};
use crate::cell::CellType;
use crate::formula_engine::dependency::MAX_RANGE_CELLS;
use crate::formula_engine::{AstNode, CellAddr, functions, parse, resolve_area, tokenize};
use crate::utility::col_to_letter;

/// How deep one defined name may refer to another before it is treated as unresolvable.
const MAX_NAME_DEPTH: usize = 16;

/// The outcome of [`Workbook::recalculate_report`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecalcReport {
    /// Formula cells whose result was computed and cached.
    pub computed: usize,
    /// Formula cells left without a cached result, each with the reason. Excel computes them
    /// when it opens the file, since every saved workbook asks for a full calculation on load.
    pub not_computed: Vec<NotComputed>,
    /// Cells in a circular reference, or depending on one, as `Sheet!A1`. They are also in
    /// [`RecalcReport::not_computed`].
    pub circular: Vec<String>,
}

impl RecalcReport {
    /// Whether every formula has a computed result.
    pub fn is_complete(&self) -> bool {
        self.not_computed.is_empty()
    }
}

/// A formula cell the engine left without a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotComputed {
    /// The sheet's name.
    pub sheet: String,
    /// The cell, e.g. `B7`.
    pub cell: String,
    /// Why it has no result, e.g. `function SUMPRODUCT is not computed by this engine`.
    pub reason: String,
}

fn cell_name(row: u32, col: u16) -> String {
    format!("{}{}", col_to_letter(col), row + 1)
}

impl Workbook {
    /// Recalculates every formula the engine can compute and reports the ones it cannot.
    ///
    /// A formula is computed when every function it calls is one the engine implements (see
    /// [`functions::is_supported`]), every sheet and defined name it uses exists, and it uses
    /// no structured (`Table[Column]`), R1C1 or whole-column reference. Cross-sheet references
    /// and defined names are resolved. Text, boolean and error results are cached as such.
    ///
    /// A formula that cannot be computed — or depends on one that cannot, or is part of a
    /// circular reference — has its cached result removed rather than kept stale or set to
    /// 0, unless the caller gave it with `write_formula_with_result`. Array and dynamic-array
    /// formulas are always left to Excel. Every saved workbook carries `fullCalcOnLoad`, so
    /// Excel computes all of them on open.
    ///
    /// Only sheets that were created or edited in memory are recalculated; the formulas of an
    /// opened sheet that was never touched keep the results Excel saved.
    ///
    /// # Example
    ///
    /// ```
    /// use zavora_xlsx::{CellValue, Workbook};
    ///
    /// let mut wb = Workbook::new();
    /// wb.add_worksheet_with_name("Summary")?;
    /// wb.worksheet(0)?.write(0, 0, 10.0)?;
    /// wb.worksheet(1)?.write_formula(0, 0, "Sheet1!A1*2")?;
    /// wb.worksheet(1)?.write_formula(1, 0, "SUMPRODUCT(Sheet1!A1:A2)")?;
    ///
    /// let report = wb.recalculate_report();
    /// assert_eq!(report.computed, 1);
    /// assert_eq!(report.not_computed[0].cell, "A2");
    /// let CellValue::Formula { cached_value, .. } = wb.worksheet(1)?.read_cell(0, 0) else {
    ///     unreachable!()
    /// };
    /// assert_eq!(*cached_value, CellValue::Number(20.0));
    /// # Ok::<(), zavora_xlsx::Error>(())
    /// ```
    pub fn recalculate_report(&mut self) -> RecalcReport {
        for i in 0..self.worksheets.len() {
            let _ = self.worksheet(i);
        }
        let sheet_names: Vec<String> = self.worksheets.iter().map(|ws| ws.name.clone()).collect();
        let sheet_index = |name: &str| -> Option<usize> {
            sheet_names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(name))
        };

        // Defined names, by lower-cased name and scope.
        let mut names: HashMap<(String, Option<usize>), Result<AstNode, String>> = HashMap::new();
        for dn in &self.scoped_defined_names {
            if dn.name.starts_with("_xlnm.") {
                continue;
            }
            let scope = match dn.scope {
                DefinedNameScope::Workbook => None,
                DefinedNameScope::Sheet(i) => Some(i),
            };
            let text = dn.formula.trim().trim_start_matches('=');
            let parsed = tokenize(text)
                .map_err(|e| e.to_string())
                .and_then(|t| parse(&t).map_err(|e| e.to_string()));
            names.insert((dn.name.to_lowercase(), scope), parsed);
        }

        let mut computable: Vec<(CellAddr, AstNode)> = Vec::new();
        let mut blocked: Vec<(CellAddr, String)> = Vec::new();
        for (sheet, ws) in self.worksheets.iter().enumerate() {
            for (&row, cols) in &ws.cells {
                for (&col, (cell, _)) in cols {
                    let addr = CellAddr { sheet, row, col };
                    match cell {
                        CellType::Formula { text, .. } => {
                            let ast = match tokenize(text)
                                .map_err(|e| e.to_string())
                                .and_then(|t| parse(&t).map_err(|e| e.to_string()))
                            {
                                Ok(ast) => ast,
                                Err(e) => {
                                    blocked.push((
                                        addr,
                                        format!("the formula could not be parsed ({e})"),
                                    ));
                                    continue;
                                }
                            };
                            match resolve_names(ast, sheet, &names, 0).and_then(|ast| {
                                unsupported(&ast, sheet, &sheet_index).map_or(Ok(ast), Err)
                            }) {
                                Ok(ast) => computable.push((addr, ast)),
                                Err(reason) => blocked.push((addr, reason)),
                            }
                        }
                        CellType::ArrayFormula { .. } | CellType::DynamicFormula { .. } => blocked
                            .push((
                                addr,
                                "array formulas are computed by Excel when the file opens".into(),
                            )),
                        _ => {}
                    }
                }
            }
        }

        let blocked_cells: Vec<CellAddr> = blocked.iter().map(|(a, _)| *a).collect();
        let mut ctx = WorkbookCellContext {
            worksheets: &mut self.worksheets,
        };
        let outcome =
            crate::formula_engine::recalculate_except(&computable, &blocked_cells, &mut ctx);

        let label = |a: &CellAddr| format!("{}!{}", sheet_names[a.sheet], cell_name(a.row, a.col));
        let mut not_computed: Vec<NotComputed> = Vec::new();
        let mut listed: HashSet<CellAddr> = HashSet::new();
        for (addr, reason) in &blocked {
            if listed.insert(*addr) {
                not_computed.push(NotComputed {
                    sheet: sheet_names[addr.sheet].clone(),
                    cell: cell_name(addr.row, addr.col),
                    reason: reason.clone(),
                });
            }
        }
        for (addr, cause) in &outcome.blocked_dependents {
            if listed.insert(*addr) {
                not_computed.push(NotComputed {
                    sheet: sheet_names[addr.sheet].clone(),
                    cell: cell_name(addr.row, addr.col),
                    reason: format!("it depends on {}, which is not computed", label(cause)),
                });
            }
        }
        for addr in &outcome.circular {
            if listed.insert(*addr) {
                not_computed.push(NotComputed {
                    sheet: sheet_names[addr.sheet].clone(),
                    cell: cell_name(addr.row, addr.col),
                    reason: "it is part of, or depends on, a circular reference".into(),
                });
            }
        }
        RecalcReport {
            computed: outcome.evaluated,
            not_computed,
            circular: outcome.circular.iter().map(label).collect(),
        }
    }
}

/// Replaces every defined name in `node` with its definition, the sheet's own name first.
fn resolve_names(
    node: AstNode,
    sheet: usize,
    names: &HashMap<(String, Option<usize>), Result<AstNode, String>>,
    depth: usize,
) -> Result<AstNode, String> {
    let recurse = |n: AstNode| resolve_names(n, sheet, names, depth);
    Ok(match node {
        AstNode::Name(name) => {
            let key = name.to_lowercase();
            let found = names
                .get(&(key.clone(), Some(sheet)))
                .or_else(|| names.get(&(key, None)));
            match found {
                None => return Err(format!("the name '{name}' is not defined")),
                Some(Err(e)) => {
                    return Err(format!(
                        "the definition of the name '{name}' could not be parsed ({e})"
                    ));
                }
                Some(Ok(_)) if depth >= MAX_NAME_DEPTH => {
                    return Err(format!("the name '{name}' refers to itself"));
                }
                Some(Ok(def)) => resolve_names(def.clone(), sheet, names, depth + 1)?,
            }
        }
        AstNode::Range { start, end } => AstNode::Range {
            start: Box::new(recurse(*start)?),
            end: Box::new(recurse(*end)?),
        },
        AstNode::BinaryOp { op, left, right } => AstNode::BinaryOp {
            op,
            left: Box::new(recurse(*left)?),
            right: Box::new(recurse(*right)?),
        },
        AstNode::UnaryOp { op, operand } => AstNode::UnaryOp {
            op,
            operand: Box::new(recurse(*operand)?),
        },
        AstNode::FunctionCall { name, args } => AstNode::FunctionCall {
            name,
            args: args.into_iter().map(recurse).collect::<Result<_, _>>()?,
        },
        AstNode::Array { rows } => AstNode::Array {
            rows: rows
                .into_iter()
                .map(|row| row.into_iter().map(recurse).collect::<Result<_, _>>())
                .collect::<Result<_, _>>()?,
        },
        other @ (AstNode::Number(_)
        | AstNode::String(_)
        | AstNode::Bool(_)
        | AstNode::Error(_)
        | AstNode::CellRef { .. }
        | AstNode::R1C1Ref { .. }
        | AstNode::SheetRef { .. }
        | AstNode::StructuredRef { .. }) => other,
    })
}

/// Why the engine cannot compute `node`, if it cannot.
fn unsupported(
    node: &AstNode,
    sheet: usize,
    sheet_index: &dyn Fn(&str) -> Option<usize>,
) -> Option<String> {
    let check = |n: &AstNode| unsupported(n, sheet, sheet_index);
    match node {
        AstNode::FunctionCall { name, args } => {
            if !functions::is_supported(name) {
                return Some(format!(
                    "the function {name} is not computed by this engine"
                ));
            }
            args.iter().find_map(check)
        }
        AstNode::SheetRef { sheet: name, inner } => match sheet_index(name) {
            None => Some(format!("the sheet '{name}' does not exist")),
            Some(_) => check(inner),
        },
        AstNode::Range { start, end } => match resolve_area(start, end, sheet_index, sheet) {
            None => Some("the range is not a block of cells on one sheet".into()),
            Some(area) if area.cell_count() > MAX_RANGE_CELLS => {
                Some(format!("the range has more than {MAX_RANGE_CELLS} cells"))
            }
            Some(_) => None,
        },
        AstNode::BinaryOp { left, right, .. } => check(left).or_else(|| check(right)),
        AstNode::UnaryOp { operand, .. } => check(operand),
        AstNode::Array { rows } => rows.iter().flatten().find_map(check),
        AstNode::StructuredRef { .. } => {
            Some("structured table references are not computed by this engine".into())
        }
        AstNode::R1C1Ref { .. } => Some("R1C1 references are not computed by this engine".into()),
        AstNode::Name(name) => Some(format!("the name '{name}' is not defined")),
        AstNode::Number(_)
        | AstNode::String(_)
        | AstNode::Bool(_)
        | AstNode::Error(_)
        | AstNode::CellRef { .. } => None,
    }
}
