//! Purpose:
//! Tells the runtime which compiled function prints the stack trace of an exception.
//!
//! Called from:
//! - `crate::codegen::generate()` while it finishes the program's data.
//!
//! Key details:
//! - The runtime object is shared between programs, so the address travels in a data word. Zero
//!   means that the program never looks at a trace: the runtime then captures none.

use crate::ir::Module;

/// Emits `_throwable_trace_renderer`.
pub(in crate::codegen) fn emit_throwable_trace_renderer(module: &Module) -> String {
    let renderer = if module.throwable_traces {
        crate::names::function_symbol(crate::throwable_prelude::TRACE_FUNCTION)
    } else {
        "0".to_string()
    };
    format!(".data\n.p2align 3\n.globl _throwable_trace_renderer\n_throwable_trace_renderer:\n    .quad {renderer}\n")
}
