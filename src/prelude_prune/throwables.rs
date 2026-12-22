//! Purpose:
//! Records how a program handles its exceptions while the usage walk visits it, and answers
//! whether it can observe where one of them was created.
//!
//! Called from:
//! - `super::usage`, for every catch, throw, construction, variable read and method receiver.
//! - `crate::throwable_prelude`, which captures stack traces only for the programs that need them.
//!
//! Key details:
//! - Variables are matched by name alone, so two functions sharing `$e` count together. That can
//!   only turn the capture on for a program that did not need it.
//! - Reading the message, code, file or line of a caught exception reveals no trace. Any other use
//!   of the variable may hand the exception to code that prints it.

use std::collections::{HashMap, HashSet};

use crate::names::php_symbol_key;
use crate::parser::ast::{Expr, ExprKind};

/// Counts gathered over one program; every field only grows during the walk.
#[derive(Clone, Debug, Default)]
pub(crate) struct ThrowableUses {
    caught: HashSet<String>,
    reads: HashMap<String, usize>,
    receivers: HashMap<String, usize>,
    constructed: HashMap<String, usize>,
    thrown: HashMap<String, usize>,
    parents: Vec<(String, String)>,
    rethrows: bool,
}

/// Increments the counter of `name`, allocating its key only the first time.
fn count(counters: &mut HashMap<String, usize>, name: &str) {
    match counters.get_mut(name) {
        Some(counter) => *counter += 1,
        None => {
            counters.insert(name.to_string(), 1);
        }
    }
}

/// Folds a class name to its last segment, enough to tell an exception by its name.
fn short_key(name: &str) -> String {
    php_symbol_key(name.rsplit('\\').next().unwrap_or(name))
}

impl ThrowableUses {
    /// Records the variable a `catch` clause binds.
    pub(super) fn catch(&mut self, variable: Option<&str>) {
        self.caught.extend(variable.map(str::to_string));
    }

    /// Records one read of a variable, wherever it stands.
    pub(super) fn read(&mut self, name: &str) {
        count(&mut self.reads, name);
    }

    /// Records that a method is called on `object`, whose read is then harmless by itself.
    pub(super) fn receiver(&mut self, object: &Expr) {
        if let ExprKind::Variable(name) = &object.kind {
            count(&mut self.receivers, name);
        }
    }

    /// Records one `new`.
    pub(super) fn construct(&mut self, class: &str) {
        count(&mut self.constructed, &short_key(class));
    }

    /// Records a `throw`; only one that builds its exception throws where it was created.
    pub(super) fn throw(&mut self, thrown: &Expr) {
        match &thrown.kind {
            ExprKind::NewObject { class_name, .. } => count(&mut self.thrown, &short_key(&class_name.as_canonical())),
            _ => self.rethrows = true,
        }
    }

    /// Records the parent a class declares.
    pub(super) fn extend(&mut self, class: &str, parent: &str) {
        self.parents.push((short_key(class), short_key(parent)));
    }

    /// Returns whether a caught exception is used for more than calling its methods.
    pub(crate) fn escapes(&self) -> bool {
        self.caught.iter().any(|name| self.reads.get(name) > self.receivers.get(name))
    }

    /// Returns whether an exception can be thrown, or kept, away from where it was created.
    pub(crate) fn moves(&self) -> bool {
        if self.rethrows {
            return true;
        }
        let mut throwables: HashSet<&str> = HashSet::new();
        let known = |name: &str| name.ends_with("exception") || name.ends_with("error");
        loop {
            let before = throwables.len();
            for (class, parent) in &self.parents {
                if known(parent) || throwables.contains(parent.as_str()) {
                    throwables.insert(class);
                }
            }
            if throwables.len() == before {
                break;
            }
        }
        self.constructed.iter().any(|(class, count)| {
            (known(class) || throwables.contains(class.as_str())) && Some(count) > self.thrown.get(class)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::usage::collect;

    /// Collects the exception uses of a source fragment.
    fn uses(source: &str) -> super::ThrowableUses {
        let tokens = crate::lexer::tokenize(source).expect("fixture must tokenize");
        collect(&crate::parser::parse(&tokens).expect("fixture must parse")).throwables
    }

    /// Reading the scalar getters of a caught exception does not expose its trace.
    #[test]
    fn scalar_getters_keep_the_exception_local() {
        let uses = uses("<?php try { throw new Exception('a'); } catch (Exception $e) { echo $e->getMessage(), $e->getLine(); }");
        assert!(!uses.escapes() && !uses.moves());
    }

    /// Printing, passing or wrapping a caught exception exposes its trace.
    #[test]
    fn other_uses_of_a_caught_exception_escape() {
        for body in ["echo $e;", "f($e);", "$x = $e;", "throw new B('b', 0, $e);", "return $e;", "throw $e;"] {
            let source = format!("<?php function g() {{ try {{ f(); }} catch (Exception $e) {{ {body} }} }}");
            assert!(uses(&source).escapes(), "{body}");
        }
    }

    /// An exception stored before it is thrown was created somewhere else.
    #[test]
    fn stored_exceptions_move() {
        assert!(uses("<?php $x = new RuntimeException('a'); throw $x;").moves());
        assert!(uses("<?php class A extends Exception {} class B extends A {} function f() { return new B; }").moves());
        assert!(!uses("<?php class A extends Exception {} throw new A;").moves());
        assert!(!uses("<?php $x = new ArrayObject([]);").moves());
    }
}
