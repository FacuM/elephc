//! Purpose:
//! Types a function `static` by every value a call can enter with, not only its initializer.
//! A call reads whatever the previous one stored, so `static $x = 0; $r = $x; $x = 1.5;`
//! gives `$r` an `int|float`.
//!
//! Called from:
//! - `stmt_check::assignments::locals` for the declaration and for each merged assignment.
//! - `Checker::check_stmt`, which compares the environment after every checked statement.
//! - The function, method and top-level drivers, which walk a body again while it learns.
//!
//! Key details:
//! - The first walk starts from the initializer's type. A value that type does not hold widens
//!   the recorded entry type, and the body is walked again with the wider declaration.
//! - Each widening counts as one revision. Revisions only grow and are capped per static, after
//!   which its entry type is `mixed`, so the repetition ends.
//! - Assignments the checker rejects (`cannot reassign`) stay errors: they are not observed,
//!   except for a `null`, which every static accepts, and for any value of a static that starts
//!   as `null`, whose entry type comes from its stores alone.
//! - A name that `=&`, `unset` or `global` rebinds no longer names the static, so what it holds
//!   afterwards is not observed (`Checker::end_static_binding`).
//! - A static passed to a parameter `T &` of its initializer's scalar type `T` keeps that type:
//!   the callee addresses the cell as a raw `T` (`Checker::pin_static_reference`).
//! - EIR lowering boxes the storage of such a static on its own evidence
//!   (`ir_lower::numeric_storage`); this module only decides the types reads have.

use crate::types::{PhpType, TypeEnv};

use super::Checker;

/// Widenings one static may take before its entry type becomes `mixed`.
const MAX_REVISIONS: usize = 3;

/// The type the values of one static have when a call enters its body.
#[derive(Clone, Debug)]
pub struct StaticEntry {
    /// Initializer type this entry was widened from.
    initial: PhpType,
    /// Join of the initializer and every observed store.
    ty: PhpType,
    /// How many times `ty` was widened; never decreases.
    revisions: usize,
    /// Whether the name still refers to the static at this point of the walk.
    bound: bool,
    /// Whether a typed by-reference parameter addresses the static; never cleared.
    pinned: bool,
    /// Whether an assignment may store `null`; never cleared.
    stores_null: bool,
}

impl Checker {
    /// Returns the type `static $name = <init>` binds: the initializer's, or the wider type a
    /// previous walk of this body learned.
    ///
    /// An initializer that infers another type than before (a callee resolved since) restarts
    /// the join, so a placeholder type does not widen the static for good.
    pub(crate) fn static_entry_type(&mut self, name: &str, init: PhpType) -> PhpType {
        let key = (self.current_loop_storage_scope.clone(), name.to_string());
        let entry = self.static_entries.entry(key).or_insert_with(|| StaticEntry {
            initial: init.clone(), ty: init.clone(), revisions: 0, bound: true, pinned: false,
            stores_null: false,
        });
        entry.bound = true;
        if entry.initial != init {
            entry.pinned = false;
            entry.ty = if entry.revisions >= MAX_REVISIONS { PhpType::Mixed } else { init.clone() };
            entry.initial = init;
        }
        entry.ty.clone()
    }

    /// Records that `name` is rebound here and stops naming its static for the rest of the walk.
    ///
    /// Ignored inside a conditional scope, where the other path still writes the static.
    pub(crate) fn end_static_binding(&mut self, name: &str) {
        if self.local_conditional_depth > 0 || !self.active_statics.contains(name) {
            return;
        }
        let key = (self.current_loop_storage_scope.clone(), name.to_string());
        if let Some(entry) = self.static_entries.get_mut(&key) {
            entry.bound = false;
        }
    }

    /// Returns whether static `name` was declared without a value or with `null`, so that its
    /// declaration restricts no later assignment.
    pub(crate) fn static_starts_null(&self, name: &str) -> bool {
        let key = (self.current_loop_storage_scope.clone(), name.to_string());
        self.active_statics.contains(name)
            && self.static_entries.get(&key).is_some_and(|entry| entry.initial == PhpType::Void)
    }

    /// Records an assignment that may put `null` in static `name`.
    ///
    /// The first one counts as a revision: an earlier statement of the body may have relied on
    /// `static_object_view`.
    pub(crate) fn note_static_null_store(&mut self, name: &str) {
        if !self.active_statics.contains(name) {
            return;
        }
        let key = (self.current_loop_storage_scope.clone(), name.to_string());
        if let Some(entry) = self.static_entries.get_mut(&key) {
            if entry.bound && !entry.stores_null {
                entry.stores_null = true;
                entry.revisions += 1;
            }
        }
    }

    /// Returns the class type of a nullable-object static that can only leave `null`, never
    /// return to it.
    ///
    /// Another activation may write the static between two statements of this one, so a view of
    /// the current value holds only when no write can break it. With no `null` store in the body
    /// and no reference to the static, an object found or stored there stays an object of the
    /// static's class, though not necessarily of a subclass stored last.
    pub(crate) fn static_object_view(&self, name: &str) -> Option<PhpType> {
        if !self.active_statics.contains(name) || !self.local_binding_has_no_alias(name) {
            return None;
        }
        let key = (self.current_loop_storage_scope.clone(), name.to_string());
        let entry = self.static_entries.get(&key).filter(|entry| entry.bound && !entry.stores_null)?;
        match &entry.ty {
            PhpType::Union(members) if members.len() == 2 && members.contains(&PhpType::Void) => {
                members.iter().find(|member| matches!(member, PhpType::Object(_))).cloned()
            }
            _ => None,
        }
    }

    /// Records that a by-reference parameter of scalar type `expected` addresses static `name`,
    /// and gives the static its initializer's type back when that is the same type.
    ///
    /// Undoing an earlier widening counts as a revision, so the body is walked again.
    pub(crate) fn pin_static_reference(&mut self, name: &str, expected: &PhpType) {
        if !matches!(expected, PhpType::Int | PhpType::Float | PhpType::Bool | PhpType::Str)
            || !self.active_statics.contains(name)
        {
            return;
        }
        let key = (self.current_loop_storage_scope.clone(), name.to_string());
        let Some(entry) = self.static_entries.get_mut(&key) else { return; };
        if !entry.bound || entry.pinned || entry.initial != *expected {
            return;
        }
        entry.pinned = true;
        if entry.ty != entry.initial {
            entry.ty = entry.initial.clone();
            entry.revisions += 1;
        }
    }

    /// Widens the entry types of this body's statics to the types they hold in `env`.
    pub(crate) fn observe_static_bindings(&mut self, env: &TypeEnv) {
        if self.active_statics.is_empty() {
            return;
        }
        let bound: Vec<_> = self.active_statics.iter()
            .filter_map(|name| env.get(name).map(|ty| (name.clone(), ty.clone())))
            .collect();
        for (name, ty) in bound {
            self.observe_static_value(&name, &ty);
        }
    }

    /// Widens the entry type of static `name` when it does not hold a value of type `ty`.
    ///
    /// A no-op for any other local. Assignments call it with the stored type because the merged
    /// binding hides a `null` and some container conversions.
    pub(crate) fn observe_static_value(&mut self, name: &str, ty: &PhpType) {
        if !self.active_statics.contains(name) {
            return;
        }
        let key = (self.current_loop_storage_scope.clone(), name.to_string());
        let Some(entry) = self.static_entries.get(&key) else { return; };
        if !entry.bound || entry.pinned {
            return;
        }
        let Some(widened) = self.widened_static_entry(entry, ty) else { return; };
        if let Some(entry) = self.static_entries.get_mut(&key) {
            entry.ty = widened;
            entry.revisions += 1;
        }
    }

    /// Joins an observed value type into a static's entry type, or returns `None` when the entry
    /// already describes it.
    fn widened_static_entry(&self, entry: &StaticEntry, ty: &PhpType) -> Option<PhpType> {
        use PhpType::{Array, AssocArray, Bool, False, Float, Int, Mixed, Never, Object, Union, Void};
        let numeric = |ty: &PhpType| matches!(ty, Int | Float) || ty.is_int_float_union();
        let current = &entry.ty;
        let held = current == ty
            || matches!((current, ty), (Mixed, _) | (_, Never) | (Bool, False))
            || (current.is_int_float_union() && numeric(ty))
            || matches!((current, ty), (Array(_) | AssocArray { .. }, Array(element))
                if matches!(**element, Never))
            || matches!((current, ty), (Object(expected), Object(actual))
                if self.object_is_a(actual, expected))
            || matches!((current, ty), (Union(members), narrowed) if members.contains(narrowed)
                || matches!(narrowed, Object(actual) if members.iter().any(|member|
                    matches!(member, Object(expected) if self.object_is_a(actual, expected)))));
        if held {
            return None;
        }
        if entry.revisions + 1 >= MAX_REVISIONS {
            return Some(Mixed);
        }
        Some(match (current, ty) {
            (left, right) if numeric(left) && numeric(right) => Union(vec![Int, Float]),
            (False, Bool) => Bool,
            (Object(_), Void) => self.normalize_union_type(vec![current.clone(), Void]),
            (Void, Object(_)) => self.normalize_union_type(vec![ty.clone(), Void]),
            (Void, Union(members)) if members.iter().all(|member| matches!(member, Object(_) | Void)) => {
                self.normalize_union_type(members.iter().cloned().chain([Void]).collect())
            }
            (Object(_), Union(members)) if members.contains(current) => ty.clone(),
            (Union(members), Object(_)) if members.iter().all(|member| matches!(member, Object(_) | Void)) => {
                // A parent class replaces the subclasses seen before it.
                let others = members.iter().filter(|member| !matches!((member, ty),
                    (Object(seen), Object(parent)) if self.object_is_a(seen, parent)));
                self.normalize_union_type(others.cloned().chain([ty.clone()]).collect())
            }
            // The environment already merged the element types of a container it retyped.
            (Array(_) | AssocArray { .. }, Array(_) | AssocArray { .. }) => ty.clone(),
            _ => Mixed,
        })
    }

    /// Counts the facts a walk of `scope` or its closures learned that only another walk can
    /// apply: denied promotable views and widened statics.
    pub(crate) fn rewalk_facts_within(&self, scope: &str) -> usize {
        self.promotable_view_denials_within(scope)
            + self.static_entries.iter()
                .filter(|((walked, _), _)| crate::types::loop_storage_scope_is_within(walked, scope))
                .map(|(_, entry)| entry.revisions).sum::<usize>()
    }

    /// Counts the same facts as `rewalk_facts_within` over every body.
    pub(crate) fn rewalk_facts(&self) -> usize {
        self.promotable_view_denied.len()
            + self.static_entries.values().map(|entry| entry.revisions).sum::<usize>()
    }
}
