//! Purpose:
//! Decides whether a program needs the stack traces of its exceptions, and injects the PHP
//! functions that print them.
//!
//! Called from:
//! - `crate::reflection_prelude::inject_if_used()`, the injection point every front end shares.
//! - `crate::func_args`, `crate::ir_lower::program` and the checker's builtin exception methods,
//!   which read the decision.
//!
//! Key details:
//! - Capturing walks the call stack for every exception created, so it is on only when the
//!   program can show the result: it reads a trace, hands a caught exception to other code, or
//!   throws one away from where it was created.
//! - The functions follow `zend_exceptions.c`; `__rt_throwable_trace_capture` stores the frames.

use crate::parser::ast::{Program, Stmt};

mod generated;

/// Prints `Exception::getTraceAsString()`; the uncaught report calls it too.
pub(crate) const TRACE_FUNCTION: &str = "__elephc_throwable_trace";

/// Prints `Exception::__toString()`.
pub(crate) const TEXT_FUNCTION: &str = "__elephc_throwable_text";

std::thread_local! {
    /// Whether the compile on this thread captures traces, and whether it prints arguments exactly.
    static STATE: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// Returns whether exceptions of this compile carry the stack they were created on.
pub(crate) fn active() -> bool {
    STATE.with(|state| state.get().0)
}

/// Returns whether the program spells out a read of a trace, whose frames then list exactly the
/// arguments of each call.
///
/// That takes a hidden parameter on every function, too much for a program that only passes its
/// exceptions around: it sees the default value of an argument the caller left out.
pub(crate) fn reads_traces() -> bool {
    STATE.with(|state| state.get().1)
}

/// Adds the trace functions when the program can observe a trace.
pub(crate) fn inject_if_used(program: Program) -> Program {
    let (active, reads) = observes_traces(&program);
    STATE.with(|state| state.set((active, reads)));
    if !active {
        return program;
    }
    static DECLARATIONS: std::sync::OnceLock<Program> = std::sync::OnceLock::new();
    let mut declarations =
        DECLARATIONS.get_or_init(|| crate::synthetic_class::with_synthetic_spans(generated::declarations)).clone();
    declarations.extend(program);
    declarations
}

/// Returns whether the program can observe a trace, and whether it names a read of one.
fn observes_traces(program: &[Stmt]) -> (bool, bool) {
    let usage = crate::reflection_prelude::user_usage(program);
    let names = |name: &str| usage.methods.contains(name) || usage.literals.contains(name);
    let reads = names("gettrace") || names("gettraceasstring");
    let active = reads
        || names("getprevious")
        || names("__tostring")
        // An arity error raised for a reflected call carries the callee's frame.
        || names("invoke")
        || names("invokeargs")
        || usage.functions.contains("set_exception_handler")
        || usage.throwables.escapes()
        || usage.throwables.moves();
    (active, reads)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the decision for a source text.
    fn decision(source: &str) -> (bool, bool) {
        let tokens = crate::lexer::tokenize(source).expect("fixture must tokenize");
        observes_traces(&crate::parser::parse(&tokens).expect("fixture must parse"))
    }

    /// Programs that cannot show a trace do not pay for one.
    #[test]
    fn traces_are_captured_only_when_observable() {
        assert_eq!(decision("<?php throw new Exception('a');"), (false, false));
        assert_eq!(decision("<?php try { f(); } catch (Error $e) { echo $e->getMessage(); }"), (false, false));
        assert_eq!(decision("<?php try { f(); } catch (Error $e) { echo $e; }"), (true, false));
        assert_eq!(decision("<?php try { f(); } catch (Error $e) { echo $e->__toString(); }"), (true, false));
        assert_eq!(decision("<?php try { f(); } catch (Error $e) { print_r($e->getTrace()); }"), (true, true));
        assert_eq!(decision("<?php set_exception_handler(function ($e) { echo 'a'; });"), (true, false));
    }
}
