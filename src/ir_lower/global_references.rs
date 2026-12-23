//! Purpose:
//! Gives a program global that a body uses by reference a managed reference cell.
//! The global's symbol owns the same cell, so the name then follows every
//! ordinary by-reference path instead of the symbol-only global path.
//!
//! Called from:
//! - Function body lowering, `global` declarations, `unset()`, and by-reference rebinding.
//!
//! Key details:
//! - A function binds the name at its `global` declaration; main binds it before the body.
//! - In main the name IS the global: rebinding it by reference also rebinds the symbol, and
//!   `unset()` detaches the symbol before the name starts a new, unassigned value.
//! - A function's `$name = &$other` and `unset($name)` only change that frame, as in PHP.

use super::context::LoweringContext;
use crate::ir::{Immediate, IrType, LocalKind, Op, Ownership};
use crate::span::Span;
use crate::types::PhpType;

impl LoweringContext<'_, '_> {
    /// Binds main's by-reference globals before any statement can read, write or alias them.
    ///
    /// The bindings must dominate the whole body because a reference taken on one branch or in
    /// a loop is observed by statements lowered earlier.
    pub(crate) fn bind_main_reference_globals(&mut self) {
        if !self.in_main {
            return;
        }
        let mut names: Vec<_> = self.globals_used_by_reference.iter().cloned().collect();
        names.sort();
        for name in names {
            if self.global_can_own_ref_cell(&name) {
                self.bind_global_ref_cell(&name, None);
            }
        }
    }

    /// Returns whether `global $name` must bind the local to the global's reference cell.
    ///
    /// A name this body already lowered as an ordinary local keeps the symbol-only alias.
    pub(crate) fn global_needs_ref_cell(&self, name: &str) -> bool {
        self.globals_used_by_reference.contains(name)
            && self.eval_scope_read_param.is_none()
            && self.global_can_own_ref_cell(name)
            && (!self.has_local_slot(name) || self.global_cell_locals.contains(name))
    }

    /// Returns whether the global's symbol holds a box a reference cell can share.
    fn global_can_own_ref_cell(&self, name: &str) -> bool {
        !crate::superglobals::is_superglobal(name)
            && self.extern_global_type(name).is_none()
            && self.global_alias_type(name) == PhpType::Mixed
    }

    /// Returns whether a local of this body was bound to its global's reference cell.
    pub(crate) fn is_global_cell_local(&self, name: &str) -> bool {
        self.global_cell_locals.contains(name)
    }

    /// Binds the local `name` to a managed cell sharing the global's value.
    pub(crate) fn bind_global_ref_cell(&mut self, name: &str, span: Option<Span>) {
        self.local_kinds.insert(name.to_string(), LocalKind::PhpLocal);
        self.global_cell_locals.insert(name.to_string());
        self.adopt_global_ref_cell(name, name, span);
        self.set_local_type(name, PhpType::Mixed);
    }

    /// Makes `target` own a lease on the global's reference cell.
    pub(crate) fn adopt_global_ref_cell(&mut self, target: &str, global: &str, span: Option<Span>) {
        self.declare_local(target, PhpType::Mixed);
        self.declare_ref_cell_owner(target, PhpType::Mixed);
        let global = self.intern_global_name(global);
        let cell = self.emit_value(
            Op::AcquireGlobalRefCell, Vec::new(), Some(Immediate::GlobalName(global)),
            PhpType::Pointer(None), Op::AcquireGlobalRefCell.default_effects(), span,
        );
        // Adopting retires the cell a previous execution of this binding left behind.
        self.adopt_returned_ref_cell_into(target, cell, PhpType::Mixed, span);
    }

    /// Returns whether rebinding `name` by reference must also rebind a program global.
    pub(crate) fn rebinds_main_global(&self, name: &str) -> bool {
        self.in_main && self.global_cell_locals.contains(name)
    }

    /// Finishes binding `name` by reference to other storage when it named a global so far.
    ///
    /// In main the global's symbol follows the new binding; in a function only the local moves.
    /// Either way the storage must hold a box: a reference to raw storage, such as one element
    /// of an `array<int>`, has none to share.
    pub(crate) fn settle_global_rebinding(
        &mut self, name: &str, payload: &PhpType, span: Option<Span>,
    ) {
        if !self.is_global_cell_local(name) {
            return;
        }
        if payload.codegen_repr() != PhpType::Mixed {
            super::diagnostics::refuse(span.unwrap_or_else(Span::dummy), &format!(
                "Global ${name} cannot become a reference to storage of type {payload}: \
                 a variable that functions share through `global ${name}` holds a `mixed` value. \
                 Use a different variable name for the reference",
            ));
            return;
        }
        if !self.in_main {
            return;
        }
        let slot = self.declare_local(name, PhpType::Mixed);
        let cell = self.emit_value(
            Op::LoadLocalRefCellPtr, Vec::new(), Some(Immediate::LocalSlot(slot)),
            PhpType::Pointer(None), Op::LoadLocalRefCellPtr.default_effects(), span,
        );
        let global = self.intern_global_name(name);
        self.builder.emit_with_effects(
            Op::BindGlobalRefCell, vec![cell.value], Some(Immediate::GlobalName(global)),
            IrType::Void, PhpType::Void, Ownership::NonHeap,
            Op::BindGlobalRefCell.default_effects(), span,
        );
    }

    /// Lowers `unset($name)` in main for a global bound to a reference cell.
    ///
    /// The symbol leaves the reference set first, so other aliases keep the value, and the name
    /// is then bound to the fresh unassigned global a later store will define.
    pub(crate) fn unset_main_reference_global(&mut self, name: &str, span: Option<Span>) {
        self.unset_program_global(name, span);
        self.bind_global_ref_cell(name, span);
    }

    /// Refuses a typed scalar parameter that would address a global's boxed value.
    pub(crate) fn refuse_typed_global_reference(&self, name: &str, param: &PhpType, span: Span) {
        super::diagnostics::refuse(span, &crate::types::typed_global_reference_message(name, param));
    }
}
