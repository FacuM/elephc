//! Purpose:
//! Emits `__rt_num_str_loose_eq`, PHP's `==` between an int or float and a string.
//! It is the equality half of the engine's `compare_longs_to_string` and
//! `compare_doubles_to_string`.
//!
//! Called from:
//! - `crate::codegen_support::runtime::emitters::emit_runtime()` via
//!   `crate::codegen_support::runtime::strings`.
//! - `__rt_mixed_loose_eq`, `__rt_in_array_mixed_int`, the eval bridge's loose equality, and
//!   the inline `==` and `in_array()` lowerings.
//!
//! Key details:
//! - An int against a string that spells an int compares as `zend_long`; a double would merge
//!   neighbours beyond 2^53. Every other numeric pair compares as doubles, including integer
//!   text that overflows `zend_long`: the overflow rules of `__rt_str_smart_cmp` belong to
//!   string pairs only.
//! - A non-numeric string is compared with the number's string form. That form is numeric for
//!   every int and every finite float, so only `INF` and `-INF` can match. PHP special-cases
//!   NAN, which equals nothing, not even `"NAN"`.

use crate::codegen_support::{abi, emit::Emitter, platform::Arch};

/// Emits `__rt_num_str_loose_eq` for the active target.
///
/// Register contract (ARM64):
/// - Input: x0 = number tag (0 int, 2 float), x3 = payload word, x1/x2 = string (ptr, len)
/// - Output: x0 = 1 if loosely equal, 0 otherwise
///
/// Register contract (x86_64):
/// - Input: rdi = number tag, rsi = payload word, rax/rdx = string (ptr, len)
/// - Output: rax = 1 if loosely equal, 0 otherwise
///
/// The string arrives in the string-result registers. Nothing is allocated or released.
/// Calls: `__rt_str_numeric_ex`.
pub fn emit_num_str_loose_eq(emitter: &mut Emitter) {
    if emitter.target.arch == Arch::X86_64 {
        emit_num_str_loose_eq_linux_x86_64(emitter);
        return;
    }

    emitter.blank();
    emitter.comment("--- runtime: num_str_loose_eq ---");
    emitter.label_global("__rt_num_str_loose_eq");

    emitter.instruction("sub sp, sp, #48");                                     // allocate slots for both operands across the classification
    emitter.instruction("stp x29, x30, [sp, #32]");                             // save frame pointer and return address
    emitter.instruction("add x29, sp, #32");                                    // establish a stable helper frame pointer
    emitter.instruction("stp x0, x3, [sp, #0]");                                // save the number tag and payload word
    emitter.instruction("stp x1, x2, [sp, #16]");                               // save the string pointer and length
    emitter.instruction("bl __rt_str_numeric_ex");                              // classify the string as integer, double or non-numeric
    emitter.instruction("ldp x9, x10, [sp, #0]");                               // reload the number tag and payload word
    emitter.instruction("cbz x0, __rt_nsle_text");                              // a non-numeric string compares with the number as text
    emitter.instruction("cbz x9, __rt_nsle_int");                               // an int operand may compare exactly
    emitter.instruction("fmov d1, x10");                                        // reinterpret the payload word as the float operand
    emitter.instruction("cbz x1, __rt_nsle_doubles");                           // a float-form string already sits in d0
    emitter.instruction("scvtf d0, x3");                                        // widen the integer string for the float comparison
    emitter.instruction("b __rt_nsle_doubles");                                 // compare both operands as doubles
    emitter.label("__rt_nsle_int");
    emitter.instruction("cbz x1, __rt_nsle_widen_int");                         // a float-form or overflowing string compares as a double
    emitter.instruction("cmp x10, x3");                                         // compare the int with the integer string exactly
    emitter.instruction("cset x0, eq");                                         // materialize the exact integer equality
    emitter.instruction("b __rt_nsle_done");                                    // return the integer result
    emitter.label("__rt_nsle_widen_int");
    emitter.instruction("scvtf d1, x10");                                       // widen the int operand to match the parsed double
    emitter.label("__rt_nsle_doubles");
    emitter.instruction("fcmp d1, d0");                                         // compare both numeric values
    emitter.instruction("cset x0, eq");                                         // NaN stays unordered and therefore unequal
    emitter.instruction("b __rt_nsle_done");                                    // return the double result

    // -- only an infinite float has a string form that is not itself numeric --
    emitter.label("__rt_nsle_text");
    emitter.instruction("cmp x9, #2");                                          // is the number a float?
    emitter.instruction("b.ne __rt_nsle_false");                                // an int never spells a non-numeric string
    emitter.instruction("ldp x11, x12, [sp, #16]");                             // reload the string pointer and length
    emitter.instruction("mov x13, #0x7ff0000000000000");                        // bit pattern of positive infinity
    emitter.instruction("cmp x10, x13");                                        // is the float INF?
    emitter.instruction("b.eq __rt_nsle_inf");                                  // INF must match the three-byte text
    emitter.instruction("mov x13, #0xfff0000000000000");                        // bit pattern of negative infinity
    emitter.instruction("cmp x10, x13");                                        // is the float -INF?
    emitter.instruction("b.ne __rt_nsle_false");                                // finite floats and NaN never equal a non-numeric string
    emitter.instruction("cbz x12, __rt_nsle_false");                            // an empty string has no sign byte to read
    emitter.instruction("ldrb w13, [x11], #1");                                 // read the sign byte and step past it
    emitter.instruction("sub x12, x12, #1");                                    // leave only the bytes after the sign
    emitter.instruction("cmp w13, #45");                                        // does the text start with a minus sign?
    emitter.instruction("b.ne __rt_nsle_false");                                // -INF needs the sign
    emitter.label("__rt_nsle_inf");
    emitter.instruction("cmp x12, #3");                                         // INF is exactly three bytes long
    emitter.instruction("b.ne __rt_nsle_false");                                // any other length is different text
    emitter.instruction("ldrh w13, [x11]");                                     // load the first two bytes
    emitter.instruction("ldrb w14, [x11, #2]");                                 // load the third byte
    emitter.instruction("orr w13, w13, w14, lsl #16");                          // pack the three bytes into one word
    emitter.instruction("movz w14, #0x4e49");                                   // little-endian bytes of 'IN'
    emitter.instruction("movk w14, #0x46, lsl #16");                            // followed by 'F'
    emitter.instruction("cmp w13, w14");                                        // the comparison is case-sensitive, as in PHP
    emitter.instruction("cset x0, eq");                                         // materialize the text equality
    emitter.instruction("b __rt_nsle_done");                                    // return the text result
    emitter.label("__rt_nsle_false");
    emitter.instruction("mov x0, #0");                                          // report the operands as different
    emitter.label("__rt_nsle_done");
    emitter.instruction("ldp x29, x30, [sp, #32]");                             // restore frame pointer and return address
    emitter.instruction("add sp, sp, #48");                                     // release the helper stack frame
    emitter.instruction("ret");                                                 // return the loose-equality result
}

/// Emits the x86_64 Linux implementation of `__rt_num_str_loose_eq`.
///
/// Identical logic to the ARM64 path, with the string in rax/rdx, the tag in rdi and the
/// payload word in rsi.
fn emit_num_str_loose_eq_linux_x86_64(emitter: &mut Emitter) {
    emitter.blank();
    emitter.comment("--- runtime: num_str_loose_eq ---");
    emitter.label_global("__rt_num_str_loose_eq");

    emitter.instruction("push rbp");                                            // save the caller frame pointer before the nested call
    emitter.instruction("mov rbp, rsp");                                        // establish a stable helper frame pointer
    emitter.instruction("sub rsp, 32");                                         // allocate aligned slots for both operands
    emitter.instruction("mov QWORD PTR [rbp - 8], rdi");                        // save the number tag
    emitter.instruction("mov QWORD PTR [rbp - 16], rsi");                       // save the number payload word
    emitter.instruction("mov QWORD PTR [rbp - 24], rax");                       // save the string pointer
    emitter.instruction("mov QWORD PTR [rbp - 32], rdx");                       // save the string length
    abi::emit_call_label(emitter, "__rt_str_numeric_ex");                       // classify the string as integer, double or non-numeric
    emitter.instruction("mov r10, QWORD PTR [rbp - 16]");                       // reload the number payload word
    emitter.instruction("test rax, rax");                                       // did the whole string parse as a number?
    emitter.instruction("je __rt_nsle_text");                                   // a non-numeric string compares with the number as text
    emitter.instruction("cmp QWORD PTR [rbp - 8], 0");                          // is the number an int?
    emitter.instruction("je __rt_nsle_int");                                    // an int operand may compare exactly
    emitter.instruction("movq xmm1, r10");                                      // reinterpret the payload word as the float operand
    emitter.instruction("test rdx, rdx");                                       // did the string spell an integer?
    emitter.instruction("je __rt_nsle_doubles");                                // a float-form string already sits in xmm0
    emitter.instruction("cvtsi2sd xmm0, r8");                                   // widen the integer string for the float comparison
    emitter.instruction("jmp __rt_nsle_doubles");                               // compare both operands as doubles
    emitter.label("__rt_nsle_int");
    emitter.instruction("test rdx, rdx");                                       // did the string spell an integer?
    emitter.instruction("je __rt_nsle_widen_int");                              // a float-form or overflowing string compares as a double
    emitter.instruction("cmp r10, r8");                                         // compare the int with the integer string exactly
    emitter.instruction("jmp __rt_nsle_flags");                                 // materialize the exact integer equality
    emitter.label("__rt_nsle_widen_int");
    emitter.instruction("cvtsi2sd xmm1, r10");                                  // widen the int operand to match the parsed double
    emitter.label("__rt_nsle_doubles");
    emitter.instruction("ucomisd xmm1, xmm0");                                  // compare both numeric values
    emitter.instruction("jp __rt_nsle_false");                                  // NaN is unordered and therefore unequal
    emitter.instruction("jmp __rt_nsle_flags");                                 // materialize the double equality

    // -- only an infinite float has a string form that is not itself numeric --
    emitter.label("__rt_nsle_text");
    emitter.instruction("cmp QWORD PTR [rbp - 8], 2");                          // is the number a float?
    emitter.instruction("jne __rt_nsle_false");                                 // an int never spells a non-numeric string
    emitter.instruction("mov r8, QWORD PTR [rbp - 24]");                        // reload the string pointer
    emitter.instruction("mov r9, QWORD PTR [rbp - 32]");                        // reload the string length
    emitter.instruction("movabs r11, 0x7ff0000000000000");                      // bit pattern of positive infinity
    emitter.instruction("cmp r10, r11");                                        // is the float INF?
    emitter.instruction("je __rt_nsle_inf");                                    // INF must match the three-byte text
    emitter.instruction("movabs r11, 0xfff0000000000000");                      // bit pattern of negative infinity
    emitter.instruction("cmp r10, r11");                                        // is the float -INF?
    emitter.instruction("jne __rt_nsle_false");                                 // finite floats and NaN never equal a non-numeric string
    emitter.instruction("test r9, r9");                                         // is there a sign byte to read?
    emitter.instruction("je __rt_nsle_false");                                  // an empty string is different text
    emitter.instruction("cmp BYTE PTR [r8], 45");                               // does the text start with a minus sign?
    emitter.instruction("jne __rt_nsle_false");                                 // -INF needs the sign
    emitter.instruction("inc r8");                                              // step past the sign byte
    emitter.instruction("dec r9");                                              // leave only the bytes after the sign
    emitter.label("__rt_nsle_inf");
    emitter.instruction("cmp r9, 3");                                           // INF is exactly three bytes long
    emitter.instruction("jne __rt_nsle_false");                                 // any other length is different text
    emitter.instruction("cmp WORD PTR [r8], 0x4e49");                           // compare the first two bytes with 'IN'
    emitter.instruction("jne __rt_nsle_false");                                 // the comparison is case-sensitive, as in PHP
    emitter.instruction("cmp BYTE PTR [r8 + 2], 70");                           // compare the third byte with 'F'
    emitter.label("__rt_nsle_flags");
    emitter.instruction("sete al");                                             // materialize the equality of the last comparison
    emitter.instruction("movzx eax, al");                                       // widen the boolean byte into the result register
    emitter.instruction("jmp __rt_nsle_done");                                  // return the comparison result
    emitter.label("__rt_nsle_false");
    emitter.instruction("xor eax, eax");                                        // report the operands as different
    emitter.label("__rt_nsle_done");
    emitter.instruction("add rsp, 32");                                         // release the helper stack frame
    emitter.instruction("pop rbp");                                             // restore the caller frame pointer
    emitter.instruction("ret");                                                 // return the loose-equality result
}
