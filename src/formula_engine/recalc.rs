//! Recalculation engine: integrates dependency graph, cycle detection,
//! and volatile function handling into a single `recalculate()` flow.

use std::collections::HashSet;

use crate::formula_engine::ast::AstNode;
use crate::formula_engine::dependency::{CellAddr, DependencyGraph};
use crate::formula_engine::evaluator::{CellContext, Value, evaluate};

/// Set of function names that are volatile (must be re-evaluated every time).
const VOLATILE_FUNCTIONS: &[&str] = &["RAND", "RANDBETWEEN", "NOW", "TODAY", "INDIRECT"];

/// Error returned when recalculation encounters a circular reference.
#[derive(Debug, Clone, PartialEq)]
pub struct CircularRefError {
    /// The cells involved in the cycle.
    pub cells: Vec<CellAddr>,
}

impl std::fmt::Display for CircularRefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Circular reference detected involving cells: ")?;
        for (i, cell) in self.cells.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "sheet{}!R{}C{}", cell.sheet, cell.row + 1, cell.col + 1)?;
        }
        Ok(())
    }
}

impl std::error::Error for CircularRefError {}

/// A mutable cell context that supports writing computed values back.
pub trait MutableCellContext: CellContext {
    /// Set the value of a cell after evaluation.
    fn set_cell(&mut self, sheet: usize, row: u32, col: u16, val: Value);

    /// Forget a formula cell's result because it could not be computed. The default does
    /// nothing.
    fn clear_result(&mut self, _sheet: usize, _row: u32, _col: u16) {}
}

/// A simple mutable context for testing.
pub struct MutableSimpleContext {
    pub cells: Vec<std::collections::HashMap<(u32, u16), Value>>,
}

impl MutableSimpleContext {
    pub fn new(num_sheets: usize) -> Self {
        Self {
            cells: vec![std::collections::HashMap::new(); num_sheets],
        }
    }

    pub fn set(&mut self, sheet: usize, row: u32, col: u16, val: Value) {
        self.cells[sheet].insert((row, col), val);
    }

    pub fn get(&self, sheet: usize, row: u32, col: u16) -> Value {
        self.cells
            .get(sheet)
            .and_then(|s| s.get(&(row, col)))
            .cloned()
            .unwrap_or(Value::Empty)
    }
}

impl CellContext for MutableSimpleContext {
    fn get_cell(&self, sheet: usize, row: u32, col: u16) -> Value {
        self.get(sheet, row, col)
    }
}

impl MutableCellContext for MutableSimpleContext {
    fn set_cell(&mut self, sheet: usize, row: u32, col: u16, val: Value) {
        self.set(sheet, row, col, val);
    }
}

/// What [`recalculate_except`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecalcOutcome {
    /// Formula cells evaluated (volatile cells and their dependents count twice).
    pub evaluated: usize,
    /// Formula cells left without a result because they depend, directly or through other
    /// formulas, on a blocked cell: each with the blocked cell it depends on.
    pub blocked_dependents: Vec<(CellAddr, CellAddr)>,
    /// Formula cells in a circular reference or depending on one; none of them was evaluated.
    pub circular: Vec<CellAddr>,
}

/// Recalculate all formula cells in dependency order.
///
/// 1. Builds the dependency graph from the provided formulas.
/// 2. Detects circular references.
/// 3. Computes topological order.
/// 4. Evaluates each cell in order, writing results back to the context.
/// 5. Re-evaluates volatile cells and their dependents.
///
/// Cells outside any circular reference are evaluated even when one exists; the cells in it,
/// and those depending on it, are cleared with [`MutableCellContext::clear_result`] and
/// returned in the error.
///
/// Returns the number of cells evaluated.
pub fn recalculate(
    formulas: &[(CellAddr, AstNode)],
    ctx: &mut dyn MutableCellContext,
) -> Result<usize, CircularRefError> {
    let outcome = recalculate_except(formulas, &[], ctx);
    if outcome.circular.is_empty() {
        Ok(outcome.evaluated)
    } else {
        Err(CircularRefError {
            cells: outcome.circular,
        })
    }
}

/// Recalculate the formulas in `formulas`, leaving out those that depend on a `blocked` cell.
///
/// `blocked` names formula cells the caller cannot evaluate (unsupported functions, unknown
/// names, ...). Neither they nor the formulas depending on them are evaluated: those are
/// cleared with [`MutableCellContext::clear_result`] and listed in the outcome, so no result
/// computed from a missing value is written. Formulas in, or depending on, a circular
/// reference are handled the same way. Everything else is evaluated in dependency order.
pub fn recalculate_except(
    formulas: &[(CellAddr, AstNode)],
    blocked: &[CellAddr],
    ctx: &mut dyn MutableCellContext,
) -> RecalcOutcome {
    let refs: Vec<(CellAddr, &AstNode)> = formulas.iter().map(|(addr, ast)| (*addr, ast)).collect();
    let graph = DependencyGraph::build_from_formulas_with(&refs, &|name| ctx.sheet_index(name));
    let formula_map: std::collections::HashMap<CellAddr, &AstNode> =
        formulas.iter().map(|(addr, ast)| (*addr, ast)).collect();
    let mut outcome = RecalcOutcome::default();

    // Formulas downstream of a blocked cell get no result.
    let mut tainted: HashSet<CellAddr> = HashSet::new();
    for &cell in blocked {
        for dep in graph.dependents_of(cell) {
            if formula_map.contains_key(&dep) && tainted.insert(dep) {
                outcome.blocked_dependents.push((dep, cell));
            }
        }
    }

    // Kahn's algorithm leaves every node of a cycle, and everything downstream of one, unordered.
    let order = match graph.topological_order() {
        Ok(order) => order,
        Err(stuck) => {
            let stuck: HashSet<CellAddr> = stuck.into_iter().collect();
            let mut circular: Vec<CellAddr> = stuck
                .iter()
                .copied()
                .filter(|c| formula_map.contains_key(c) && !tainted.contains(c))
                .collect();
            circular.sort_by_key(|c| (c.sheet, c.row, c.col));
            outcome.circular = circular;
            let mut order = graph.topological_order_partial();
            order.retain(|c| !stuck.contains(c));
            order
        }
    };
    let skipped: HashSet<CellAddr> = tainted
        .iter()
        .copied()
        .chain(outcome.circular.iter().copied())
        .chain(blocked.iter().copied())
        .collect();
    for cell in &skipped {
        ctx.clear_result(cell.sheet, cell.row, cell.col);
    }

    // Formulas nothing refers to and that refer to nothing are not in the graph.
    let mut order = order;
    let in_graph: HashSet<CellAddr> = order.iter().copied().collect();
    for (addr, _) in formulas {
        if !in_graph.contains(addr) && !skipped.contains(addr) && !graph.has_node(*addr) {
            order.push(*addr);
        }
    }

    let volatile_cells: HashSet<CellAddr> = formulas
        .iter()
        .filter(|(addr, ast)| contains_volatile(ast) && !skipped.contains(addr))
        .map(|(addr, _)| *addr)
        .collect();

    for cell in &order {
        if skipped.contains(cell) {
            continue;
        }
        if let Some(ast) = formula_map.get(cell) {
            let val = evaluate(ast, ctx, cell.sheet);
            ctx.set_cell(cell.sheet, cell.row, cell.col, val);
            outcome.evaluated += 1;
        }
    }

    // Re-evaluate volatile cells and their dependents
    if !volatile_cells.is_empty() {
        let mut to_reevaluate: HashSet<CellAddr> = volatile_cells.clone();
        for &vcell in &volatile_cells {
            for dep in graph.dependents_of(vcell) {
                to_reevaluate.insert(dep);
            }
        }
        for cell in &order {
            if to_reevaluate.contains(cell)
                && !skipped.contains(cell)
                && let Some(ast) = formula_map.get(cell)
            {
                let val = evaluate(ast, ctx, cell.sheet);
                ctx.set_cell(cell.sheet, cell.row, cell.col, val);
                outcome.evaluated += 1;
            }
        }
    }

    outcome
}

/// Check if an AST contains any volatile function calls.
fn contains_volatile(node: &AstNode) -> bool {
    match node {
        AstNode::FunctionCall { name, args } => {
            if VOLATILE_FUNCTIONS.contains(&name.as_str()) {
                return true;
            }
            args.iter().any(contains_volatile)
        }
        AstNode::BinaryOp { left, right, .. } => {
            contains_volatile(left) || contains_volatile(right)
        }
        AstNode::UnaryOp { operand, .. } => contains_volatile(operand),
        AstNode::Range { start, end } => contains_volatile(start) || contains_volatile(end),
        AstNode::SheetRef { inner, .. } => contains_volatile(inner),
        AstNode::Array { rows } => rows.iter().any(|row| row.iter().any(contains_volatile)),
        _ => false,
    }
}

/// Check if a function name is volatile.
pub fn is_volatile(name: &str) -> bool {
    VOLATILE_FUNCTIONS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula_engine::{parse, tokenize};

    fn addr(sheet: usize, row: u32, col: u16) -> CellAddr {
        CellAddr { sheet, row, col }
    }

    fn parse_ast(formula: &str) -> AstNode {
        let tokens = tokenize(formula).unwrap();
        parse(&tokens).unwrap()
    }

    #[test]
    fn test_recalculate_linear_chain() {
        // A1 = 10 (constant, not a formula)
        // B1 = A1 + 1
        // C1 = B1 * 2
        let mut ctx = MutableSimpleContext::new(1);
        ctx.set(0, 0, 0, Value::Number(10.0)); // A1 = 10

        let formulas = vec![
            (addr(0, 0, 1), parse_ast("A1+1")), // B1
            (addr(0, 0, 2), parse_ast("B1*2")), // C1
        ];

        let count = recalculate(&formulas, &mut ctx).unwrap();
        assert_eq!(count, 2);
        assert_eq!(ctx.get(0, 0, 1), Value::Number(11.0)); // B1 = 10+1
        assert_eq!(ctx.get(0, 0, 2), Value::Number(22.0)); // C1 = 11*2
    }

    #[test]
    fn test_recalculate_circular_reference() {
        // A1 = B1 + 1
        // B1 = A1 + 1
        let mut ctx = MutableSimpleContext::new(1);

        let formulas = vec![
            (addr(0, 0, 0), parse_ast("B1+1")),
            (addr(0, 0, 1), parse_ast("A1+1")),
        ];

        let result = recalculate(&formulas, &mut ctx);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.cells.contains(&addr(0, 0, 0)));
        assert!(err.cells.contains(&addr(0, 0, 1)));
    }

    #[test]
    fn test_recalculate_volatile_function() {
        // A1 = TODAY() — volatile
        // B1 = A1 + 1 — depends on volatile
        let mut ctx = MutableSimpleContext::new(1);

        let formulas = vec![
            (addr(0, 0, 0), parse_ast("TODAY()")),
            (addr(0, 0, 1), parse_ast("A1+1")),
        ];

        let count = recalculate(&formulas, &mut ctx).unwrap();
        // Both cells evaluated initially, then both re-evaluated (volatile + dependent)
        assert_eq!(count, 4);

        // TODAY() returns 45292.0 in test mode
        assert_eq!(ctx.get(0, 0, 0), Value::Number(45292.0));
        assert_eq!(ctx.get(0, 0, 1), Value::Number(45293.0));
    }

    #[test]
    fn test_contains_volatile() {
        assert!(contains_volatile(&parse_ast("TODAY()")));
        assert!(contains_volatile(&parse_ast("NOW()+1")));
        assert!(contains_volatile(&parse_ast("A1+RAND()")));
        assert!(!contains_volatile(&parse_ast("SUM(A1:A5)")));
        assert!(!contains_volatile(&parse_ast("1+2")));
    }

    #[test]
    fn test_is_volatile() {
        assert!(is_volatile("RAND"));
        assert!(is_volatile("RANDBETWEEN"));
        assert!(is_volatile("NOW"));
        assert!(is_volatile("TODAY"));
        assert!(is_volatile("INDIRECT"));
        assert!(!is_volatile("SUM"));
        assert!(!is_volatile("IF"));
    }

    #[test]
    fn test_recalculate_diamond() {
        // A1 = 5
        // B1 = A1 * 2
        // C1 = A1 * 3
        // D1 = B1 + C1
        let mut ctx = MutableSimpleContext::new(1);
        ctx.set(0, 0, 0, Value::Number(5.0));

        let formulas = vec![
            (addr(0, 0, 1), parse_ast("A1*2")),
            (addr(0, 0, 2), parse_ast("A1*3")),
            (addr(0, 0, 3), parse_ast("B1+C1")),
        ];

        recalculate(&formulas, &mut ctx).unwrap();
        assert_eq!(ctx.get(0, 0, 1), Value::Number(10.0));
        assert_eq!(ctx.get(0, 0, 2), Value::Number(15.0));
        assert_eq!(ctx.get(0, 0, 3), Value::Number(25.0));
    }
}
