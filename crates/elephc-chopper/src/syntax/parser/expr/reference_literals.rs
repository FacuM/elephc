//! Purpose:
//! Lowers array literals that reference an element of another array, `[&$a[2]]`.
//!
//! Called from:
//! - `super::prefix` while it parses an array literal, and the statement parser.
//!
//! Key details:
//! - Lowering can only rebind a local to a new entry's cell, so a compiler local aliases the
//!   element first.
//! - The temporaries must not outlive the literal: PHP copies an array's references only while
//!   something else shares them.

use crate::syntax::parser::ast::{Expr, ExprKind, Stmt, StmtKind};

/// Stem of the local that holds a finished literal until its aliases are released.
const BUILT: &str = "__elephc_reflit_built";

/// Returns whether `expr` is an element of an array held by a local variable, however deep.
///
/// Those places can lend a managed cell to another array; typed property storage cannot.
pub(in crate::syntax::parser) fn is_local_element(expr: &Expr) -> bool {
    let ExprKind::ArrayAccess { array, .. } = &expr.kind else {
        return false;
    };
    matches!(array.kind, ExprKind::Variable(_)) || is_local_element(array)
}

/// Returns whether `expr` reads a property or something inside one.
pub(super) fn is_property_place(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::PropertyAccess { .. } | ExprKind::StaticPropertyAccess { .. } => true,
        ExprKind::ArrayAccess { array, .. } => is_property_place(array),
        _ => false,
    }
}

/// Builds a literal after binding a compiler local to each place it references.
///
/// `[&$a[2]]` becomes `$t =& $a[2]; $r = [&$t]; unset($t);` with `$r` as the value, so the
/// entry and the place share one cell. [`flatten_literal_assignment`] drops `$r` where it can.
pub(super) fn bind_referenced_places(literal: Expr, places: Vec<(String, Expr)>) -> Expr {
    if places.is_empty() {
        return literal;
    }
    let span = literal.span;
    let variable = |name: &str| Expr::new(ExprKind::Variable(name.to_string()), span);
    let temp = |stem: &str| {
        crate::syntax::names::generated_local_name(&format!("{stem}_{}_{}", span.line, span.col))
    };
    let (built, result) = (temp(BUILT), temp("__elephc_reflit_value"));
    let mut prelude: Vec<Stmt> = places
        .iter()
        .map(|(name, place)| {
            Stmt::new(StmtKind::RefAssign { target: name.clone(), source: place.clone() }, place.span)
        })
        .collect();
    prelude.push(Stmt::new(StmtKind::Assign { name: built.clone(), value: literal }, span));
    prelude.extend(places.iter().map(|(name, _)| {
        let unset = ExprKind::FunctionCall {
            name: crate::syntax::names::Name::unqualified("unset"),
            args: vec![variable(name)],
        };
        Stmt::new(StmtKind::ExprStmt(Expr::new(unset, span)), span)
    }));
    Expr::new(
        ExprKind::Assignment {
            target: Box::new(variable(&result)),
            value: Box::new(variable(&built)),
            result_target: None,
            prelude,
            conditional_value_temp: None,
        },
        span,
    )
}

/// Assigns a literal built by [`bind_referenced_places`] directly to its variable.
///
/// The expression form keeps a second copy of the array, whose entries would then count as
/// shared references when the variable is next written.
pub(in crate::syntax::parser) fn flatten_literal_assignment(mut stmt: Stmt) -> Stmt {
    let StmtKind::Assign { name, value } = &mut stmt.kind else {
        return stmt;
    };
    let ExprKind::Assignment { prelude, .. } = &mut value.kind else {
        return stmt;
    };
    let built = prelude.iter().position(|step| {
        matches!(&step.kind, StmtKind::Assign { name, .. } if name.starts_with(BUILT))
    });
    let Some(built) = built else {
        return stmt;
    };
    let mut steps = std::mem::take(prelude);
    if let StmtKind::Assign { name: target, .. } = &mut steps[built].kind {
        target.clone_from(name);
    }
    stmt.kind = StmtKind::Synthetic(steps);
    stmt
}
