//! Purpose:
//! Emits the routines that keep the call stack an exception was created on: capture, lookup and
//! release.
//!
//! Called from:
//! - Exception construction and `__rt_throw_current`, which captures for the exceptions that the
//!   runtime itself creates.
//! - `Throwable::getTrace()`, and `__rt_object_free_deep` when an exception dies.
//!
//! Key details:
//! - Traces live in `_throwable_trace_index`, one array owner per PHP object handle, so neither
//!   object layout changes. `_throwable_trace_live` counts them: freeing an object costs one load
//!   while it is zero.
//! - `_throwable_trace_renderer` holds the compiled function that prints a trace, or zero in a
//!   program that never looks at one. Zero also turns the throw-time capture off.
//! - Frame readers own every register, so capture saves the callee-saved ones for its caller.

use crate::codegen_support::{abi, emit::Emitter, platform::Arch};
use crate::types::PhpType;

const FRAME: usize = 144;
const OBJECT: usize = 8;
const TRACE: usize = 16;
const CURSOR: usize = 24;
const VALUE: usize = 32;
const COROUTINE: usize = 40;
const SAVED: usize = 48;

/// Emits the trace routines; all but `place` and `drop` take the exception in the integer result register.
pub fn emit_throwable_trace(emitter: &mut Emitter) {
    emit_ensure(emitter);
    emit_capture(emitter);
    emit_get(emitter);
    emit_place(emitter);
    emit_drop(emitter);
    emit_coroutine_outer_frames(emitter);
}

/// Lists the callee-saved integer registers a frame reader may overwrite.
fn callee_saved(arch: Arch) -> &'static [&'static str] {
    match arch {
        Arch::AArch64 => &["x19", "x20", "x21", "x22", "x23", "x24", "x25", "x26", "x27", "x28"],
        Arch::X86_64 => &["rbx", "r12", "r13", "r14", "r15"],
    }
}

/// Leaves the address of the exception's table entry in the integer result register.
fn emit_entry_address(emitter: &mut Emitter) {
    let result = abi::int_result_reg(emitter);
    let table = abi::symbol_scratch_reg(emitter);
    abi::emit_call_label(emitter, "__rt_object_handle_of");
    abi::emit_symbol_address(emitter, table, "_throwable_trace_index");
    match emitter.target.arch {
        Arch::AArch64 => emitter.instruction(&format!("add {result}, {table}, {result}, lsl #3")), // one eight-byte owner per object handle
        Arch::X86_64 => emitter.instruction(&format!("lea {result}, [{table} + {result} * 8]")), // one eight-byte owner per object handle
    }
}

/// Adds `delta` to the number of live traces.
fn emit_count(emitter: &mut Emitter, delta: i64) {
    let count = abi::secondary_scratch_reg(emitter);
    abi::emit_load_symbol_to_reg(emitter, count, "_throwable_trace_live", 0);
    match (emitter.target.arch, delta > 0) {
        (Arch::AArch64, true) => emitter.instruction(&format!("add {count}, {count}, #1")), // one more exception carries a trace
        (Arch::AArch64, false) => emitter.instruction(&format!("sub {count}, {count}, #1")), // one exception less carries a trace
        (Arch::X86_64, true) => emitter.instruction(&format!("add {count}, 1")), // one more exception carries a trace
        (Arch::X86_64, false) => emitter.instruction(&format!("sub {count}, 1")), // one exception less carries a trace
    }
    abi::emit_store_reg_to_symbol(emitter, count, "_throwable_trace_live", 0);
}

/// Allocates an empty array of boxed values in the integer result register.
fn emit_new_trace(emitter: &mut Emitter) {
    abi::emit_load_int_immediate(emitter, abi::int_arg_reg_name(emitter.target, 0), 4);
    abi::emit_load_int_immediate(emitter, abi::int_arg_reg_name(emitter.target, 1), 8);
    abi::emit_call_label(emitter, "__rt_array_new");
    let result = abi::int_result_reg(emitter);
    crate::codegen_support::arrays::emit_array_value_type_stamp(emitter, result, &PhpType::Mixed);
}

/// Emits `__rt_throwable_trace_ensure`: captures a trace for an exception that has none yet.
fn emit_ensure(emitter: &mut Emitter) {
    let result = abi::int_result_reg(emitter);
    let scratch = abi::secondary_scratch_reg(emitter);
    let done = "__rt_throwable_trace_ensure_done";
    emitter.blank();
    emitter.comment("--- runtime: throwable_trace_ensure ---");
    emitter.label_global("__rt_throwable_trace_ensure");
    abi::emit_frame_prologue(emitter, 32);
    abi::emit_load_symbol_to_reg(emitter, scratch, "_throwable_trace_renderer", 0);
    abi::emit_branch_if_zero_wide(emitter, scratch, done);
    abi::emit_branch_if_int_result_zero(emitter, done);
    abi::store_at_offset(emitter, result, OBJECT);
    // An exception thrown again keeps the stack it was created on.
    emit_entry_address(emitter);
    abi::emit_load_from_address(emitter, scratch, result, 0);
    abi::load_at_offset(emitter, result, OBJECT);
    match emitter.target.arch {
        Arch::AArch64 => emitter.instruction(&format!("cbnz {scratch}, {done}")), // the exception already has its trace
        Arch::X86_64 => {
            emitter.instruction(&format!("test {scratch}, {scratch}"));         // does the exception already have its trace?
            emitter.instruction(&format!("jnz {done}"));                        // leave it as it is
        }
    }
    abi::emit_call_label(emitter, "__rt_throwable_trace_capture");
    emitter.label(done);
    abi::emit_frame_restore(emitter, 32);
    abi::emit_return(emitter);
}

/// Emits `__rt_throwable_trace_capture`, which returns the exception it received.
fn emit_capture(emitter: &mut Emitter) {
    let arch = emitter.target.arch;
    let result = abi::int_result_reg(emitter);
    let scratch = abi::secondary_scratch_reg(emitter);
    let reader = match arch {
        Arch::AArch64 => "x10",
        Arch::X86_64 => "r10",
    };
    let (walk, next, done) = (
        "__rt_throwable_trace_capture_walk",
        "__rt_throwable_trace_capture_next",
        "__rt_throwable_trace_capture_done",
    );
    emitter.blank();
    emitter.comment("--- runtime: throwable_trace_capture ---");
    emitter.label_global("__rt_throwable_trace_capture");
    abi::emit_frame_prologue(emitter, FRAME);
    for (index, register) in callee_saved(arch).iter().enumerate() {
        abi::store_at_offset(emitter, register, SAVED + index * 8);
    }
    abi::store_at_offset(emitter, result, OBJECT);
    emit_new_trace(emitter);
    abi::store_at_offset(emitter, result, TRACE);
    abi::emit_load_symbol_to_reg(emitter, result, "_fiber_current", 0);
    abi::store_at_offset(emitter, result, COROUTINE);
    abi::emit_load_symbol_to_reg(emitter, result, "_exc_call_frame_top", 0);
    abi::store_at_offset(emitter, result, CURSOR);

    // -- ask every PHP frame of the activation chain to describe itself --
    emitter.label(walk);
    abi::load_at_offset(emitter, result, CURSOR);
    abi::emit_branch_if_int_result_zero(emitter, done);
    abi::emit_load_from_address(emitter, scratch, result, 16);
    emitter.instruction(&format!("cmp {scratch}, {result}"));                   // an ownership guard stores its own address here
    emitter.instruction(&match arch {                                           // guards are not PHP frames
        Arch::AArch64 => format!("b.eq {next}"),
        Arch::X86_64 => format!("je {next}"),
    });
    abi::emit_load_from_address(emitter, reader, result, 24);
    abi::emit_branch_if_zero_wide(emitter, reader, next);
    abi::load_at_offset(emitter, abi::int_arg_reg_name(emitter.target, 0), CURSOR);
    abi::emit_load_int_immediate(
        emitter,
        abi::int_arg_reg_name(emitter.target, 1),
        super::uncaught_report::uncaught_trace_options(),
    );
    abi::emit_load_int_immediate(emitter, abi::int_arg_reg_name(emitter.target, 2), -1);
    abi::emit_call_reg(emitter, reader);
    abi::store_at_offset(emitter, result, VALUE);
    abi::load_at_offset(emitter, abi::int_arg_reg_name(emitter.target, 0), TRACE);
    abi::load_at_offset(emitter, abi::int_arg_reg_name(emitter.target, 1), VALUE);
    abi::emit_call_label(emitter, "__rt_array_push_refcounted");
    abi::store_at_offset(emitter, result, TRACE);
    abi::load_at_offset(emitter, result, VALUE);
    abi::emit_call_label(emitter, "__rt_decref_mixed");
    emitter.label(next);
    abi::load_at_offset(emitter, result, CURSOR);
    abi::emit_load_from_address(emitter, result, result, 0);
    abi::store_at_offset(emitter, result, CURSOR);
    abi::emit_branch_if_int_result_nonzero(emitter, walk);
    abi::emit_frame_slot_address(emitter, abi::int_arg_reg_name(emitter.target, 0), COROUTINE);
    abi::emit_call_label(emitter, "__rt_coroutine_outer_frames");
    abi::store_at_offset(emitter, result, CURSOR);
    abi::emit_jump(emitter, walk);

    // -- hand the finished array to the table --
    emitter.label(done);
    abi::load_at_offset(emitter, result, OBJECT);
    emit_entry_address(emitter);
    abi::load_at_offset(emitter, scratch, TRACE);
    abi::emit_store_to_address(emitter, scratch, result, 0);
    emit_count(emitter, 1);
    abi::load_at_offset(emitter, result, OBJECT);
    for (index, register) in callee_saved(arch).iter().enumerate() {
        abi::load_at_offset(emitter, register, SAVED + index * 8);
    }
    abi::emit_frame_restore(emitter, FRAME);
    abi::emit_return(emitter);
}

/// Emits `__rt_throwable_trace_get`, which returns an owned array.
fn emit_get(emitter: &mut Emitter) {
    let result = abi::int_result_reg(emitter);
    let empty = "__rt_throwable_trace_get_empty";
    let done = "__rt_throwable_trace_get_done";
    emitter.blank();
    emitter.comment("--- runtime: throwable_trace_get ---");
    emitter.label_global("__rt_throwable_trace_get");
    abi::emit_frame_prologue(emitter, 16);
    emit_entry_address(emitter);
    abi::emit_load_from_address(emitter, result, result, 0);
    abi::emit_branch_if_int_result_zero(emitter, empty);
    abi::emit_call_label(emitter, "__rt_incref");
    abi::emit_jump(emitter, done);
    emitter.label(empty);
    emit_new_trace(emitter);
    emitter.label(done);
    abi::emit_frame_restore(emitter, 16);
    abi::emit_return(emitter);
}

/// Emits `__rt_throwable_trace_place(exception, line, trace)`, which moves an exception with the
/// ordinary payload; its trace is retained, and ignored in a program that keeps none.
fn emit_place(emitter: &mut Emitter) {
    let result = abi::int_result_reg(emitter);
    let done = "__rt_throwable_trace_place_done";
    let [object, line, trace] = [0, 1, 2].map(|index| abi::int_arg_reg_name(emitter.target, index));
    emitter.blank();
    emitter.comment("--- runtime: throwable_trace_place ---");
    emitter.label_global("__rt_throwable_trace_place");
    abi::emit_frame_prologue(emitter, 32);
    abi::emit_store_to_address(emitter, line, object, crate::codegen_support::sentinels::THROWABLE_CREATION_LINE_OFFSET as usize);
    abi::store_at_offset(emitter, trace, TRACE);
    abi::emit_reg_move(emitter, result, object);
    emit_entry_address(emitter);
    abi::store_at_offset(emitter, result, OBJECT);
    abi::emit_load_from_address(emitter, result, result, 0);
    abi::emit_branch_if_int_result_zero(emitter, done);
    abi::emit_call_label(emitter, "__rt_decref_any");
    abi::load_at_offset(emitter, result, TRACE);
    abi::emit_call_label(emitter, "__rt_incref");
    let entry = abi::secondary_scratch_reg(emitter);
    abi::load_at_offset(emitter, result, TRACE);
    abi::load_at_offset(emitter, entry, OBJECT);
    abi::emit_store_to_address(emitter, result, entry, 0);
    emitter.label(done);
    abi::emit_frame_restore(emitter, 32);
    abi::emit_return(emitter);
}

/// Emits `__rt_throwable_trace_drop`, which releases the trace of a dying exception.
///
/// The argument arrives in the first argument register, as guarded cleanup calls pass it.
fn emit_drop(emitter: &mut Emitter) {
    let result = abi::int_result_reg(emitter);
    let done = "__rt_throwable_trace_drop_done";
    emitter.blank();
    emitter.comment("--- runtime: throwable_trace_drop ---");
    emitter.label_global("__rt_throwable_trace_drop");
    abi::emit_frame_prologue(emitter, 32);
    abi::emit_reg_move(emitter, result, abi::int_arg_reg_name(emitter.target, 0));
    emit_entry_address(emitter);
    abi::store_at_offset(emitter, result, OBJECT);
    abi::emit_load_from_address(emitter, result, result, 0);
    abi::emit_branch_if_int_result_zero(emitter, done);
    abi::store_at_offset(emitter, result, TRACE);
    emit_count(emitter, -1);
    abi::load_at_offset(emitter, result, OBJECT);
    let zero = abi::secondary_scratch_reg(emitter);
    abi::emit_load_int_immediate(emitter, zero, 0);
    abi::emit_store_to_address(emitter, zero, result, 0);
    abi::load_at_offset(emitter, result, TRACE);
    abi::emit_call_label(emitter, "__rt_decref_any");
    emitter.label(done);
    abi::emit_frame_restore(emitter, 32);
    abi::emit_return(emitter);
}

/// Emits `__rt_coroutine_outer_frames(slot)`, which continues a walk that reached the end of a
/// coroutine's stack.
///
/// `slot` holds that coroutine, or zero on the main stack. It is moved to the coroutine that
/// resumed it, and the routine returns the innermost activation there, or zero when none is left.
fn emit_coroutine_outer_frames(emitter: &mut Emitter) {
    use crate::codegen_support::runtime::fibers::{FIBER_CALLER_OFFSET, FIBER_OWN_CALL_FRAME_OFFSET};
    let result = abi::int_result_reg(emitter);
    let slot = abi::int_arg_reg_name(emitter.target, 0);
    let (next, done) = ("__rt_coroutine_outer_frames_next", "__rt_coroutine_outer_frames_done");
    let (cursor, main) = (abi::secondary_scratch_reg(emitter), "__rt_coroutine_outer_frames_main");
    emitter.blank();
    emitter.comment("--- runtime: coroutine_outer_frames ---");
    emitter.label_global("__rt_coroutine_outer_frames");
    emitter.label(next);
    match emitter.target.arch {
        Arch::AArch64 => {
            emitter.instruction(&format!("ldr {cursor}, [{slot}]"));            // the coroutine whose stack was walked
            emitter.instruction(&format!("cbz {cursor}, {done}"));              // nothing lies outside the main stack
            emitter.instruction(&format!("ldr {cursor}, [{cursor}, #{FIBER_CALLER_OFFSET}]")); // the coroutine that resumed it
            emitter.instruction(&format!("str {cursor}, [{slot}]"));            // continue the walk there
            emitter.instruction(&format!("cbz {cursor}, {main}"));              // the main stack resumed it
            emitter.instruction(&format!("ldr {cursor}, [{cursor}, #{FIBER_OWN_CALL_FRAME_OFFSET}]")); // its innermost activation
            emitter.instruction(&format!("cbz {cursor}, {next}"));              // a stack without activations is skipped
        }
        Arch::X86_64 => {
            emitter.instruction(&format!("mov {cursor}, QWORD PTR [{slot}]"));  // the coroutine whose stack was walked
            emitter.instruction(&format!("test {cursor}, {cursor}"));           // is the walk already on the main stack?
            emitter.instruction(&format!("jz {done}"));                         // nothing lies outside it
            emitter.instruction(&format!("mov {cursor}, QWORD PTR [{cursor} + {FIBER_CALLER_OFFSET}]")); // the coroutine that resumed it
            emitter.instruction(&format!("mov QWORD PTR [{slot}], {cursor}"));  // continue the walk there
            emitter.instruction(&format!("test {cursor}, {cursor}"));           // was it resumed from the main stack?
            emitter.instruction(&format!("jz {main}"));                         // whose activations are saved apart
            emitter.instruction(&format!("mov {cursor}, QWORD PTR [{cursor} + {FIBER_OWN_CALL_FRAME_OFFSET}]")); // its innermost activation
            emitter.instruction(&format!("test {cursor}, {cursor}"));           // does that stack have activations?
            emitter.instruction(&format!("jz {next}"));                         // skip one without any
        }
    }
    abi::emit_jump(emitter, done);
    emitter.label(main);
    abi::emit_load_symbol_to_reg(emitter, cursor, "_fiber_main_saved_call_frame", 0);
    emitter.label(done);
    abi::emit_reg_move(emitter, result, cursor);
    abi::emit_return(emitter);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen_support::platform::Target;

    /// Every target saves what the frame readers overwrite and publishes the array before returning.
    #[test]
    fn capture_preserves_the_callee_saved_registers_on_all_targets() {
        for name in ["macos-aarch64", "ios-arm64", "ios-sim-arm64", "linux-aarch64", "linux-x86_64"] {
            let target = Target::parse(name).unwrap();
            assert!(SAVED + callee_saved(target.arch).len() * 8 <= FRAME - 16, "{name}");
            let mut emitter = Emitter::new(target);
            emit_throwable_trace(&mut emitter);
            let asm = emitter.output();
            for routine in ["ensure", "capture", "get", "place", "drop"] {
                assert!(asm.contains(&format!("__rt_throwable_trace_{routine}:")), "{name}: {routine}");
            }
            let push = asm.find("__rt_array_push_refcounted").unwrap();
            assert!(push < asm.find("__rt_throwable_trace_get:").unwrap(), "{name}");
        }
    }
}
