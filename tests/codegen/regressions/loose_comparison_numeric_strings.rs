//! Purpose:
//! Regressions for loose equality between a number and a numeric string.
//!
//! Called from:
//! - The codegen integration harness.
//!
//! Key details:
//! - PHP compares an int with a string that spells an int as `zend_long`, so neighbours past
//!   2^53 stay distinct. Float-form and overflowing strings still compare as doubles.
//! - A string holding a NUL byte is never numeric.
//! - Only `INF` and `-INF` have a string form that is not itself numeric.
//! - Every expectation was measured against PHP 8.5.13.

use super::*;

/// PHP functions that print `==` and `!=` in both operand orders for each static typing.
const PAIR_HELPERS: &str = r#"<?php
function b(bool $x): string { return $x ? "1" : "0"; }
function mm(mixed $a, mixed $b): string { return b($a == $b) . b($b == $a) . b($a != $b) . b($b != $a); }
function ms(mixed $a, string $b): string { return b($a == $b) . b($b == $a) . b($a != $b) . b($b != $a); }
function im(int $a, mixed $b): string { return b($a == $b) . b($b == $a) . b($a != $b) . b($b != $a); }
function is(int $a, string $b): string { return b($a == $b) . b($b == $a) . b($a != $b) . b($b != $a); }
function fm(float $a, mixed $b): string { return b($a == $b) . b($b == $a) . b($a != $b) . b($b != $a); }
function fs(float $a, string $b): string { return b($a == $b) . b($b == $a) . b($a != $b) . b($b != $a); }
function ints(int $a, string $b): void { echo mm($a, $b), " ", ms($a, $b), " ", im($a, $b), " ", is($a, $b), "\n"; }
function floats(float $a, string $b): void { echo mm($a, $b), " ", ms($a, $b), " ", fm($a, $b), " ", fs($a, $b), "\n"; }
"#;

/// Repeats one `==`/`!=` result line for the four static typings of a pair.
fn expected_lines(equal: &[bool]) -> String {
    equal
        .iter()
        .map(|equal| [if *equal { "1100" } else { "0011" }; 4].join(" ") + "\n")
        .collect()
}

/// An int equals an integer string only when the 64-bit values match; other spellings and
/// text beyond `zend_long` compare as doubles.
#[test]
fn test_loose_eq_int_and_numeric_string_is_exact() {
    let source = format!(
        "{PAIR_HELPERS}{}",
        r#"
ints(9007199254740993, "9007199254740992");
ints(9007199254740993, "9007199254740993");
ints(9007199254740993, " +0009007199254740993 ");
ints(9007199254740993, "9007199254740992.0");
ints(PHP_INT_MAX, "9223372036854775806");
ints(PHP_INT_MAX, "9223372036854775807");
ints(PHP_INT_MAX, "9223372036854775808");
ints(PHP_INT_MIN, "-9223372036854775807");
ints(PHP_INT_MIN, "-9223372036854775808");
ints(5, "5.0");
ints(1000, "1e3");
ints(0, "-0");
ints(5, "5abc");
ints(0, "");
"#
    );
    assert_eq!(
        compile_and_run(&source),
        expected_lines(&[
            false, true, true, true, false, true, true, false, true, true, true, true, false, false,
        ])
    );
}

/// A NUL byte makes the string non-numeric for int and float operands alike.
#[test]
fn test_loose_eq_number_and_string_with_nul_is_false() {
    let source = format!(
        "{PAIR_HELPERS}{}",
        r#"
ints(5, "5\0");
ints(0, "0\0");
ints(0, "\0");
floats(5.0, "5\0");
floats(5.0, "5");
"#
    );
    assert_eq!(
        compile_and_run(&source),
        expected_lines(&[false, false, false, false, true])
    );
}

/// An infinite float equals its own string form; NAN equals nothing.
#[test]
fn test_loose_eq_infinite_float_and_its_string_form() {
    let source = format!(
        "{PAIR_HELPERS}{}",
        r#"
floats(INF, "INF");
floats(-INF, "-INF");
floats(INF, "1e1000");
floats(INF, "-INF");
floats(-INF, "INF");
floats(INF, "inf");
floats(INF, "INF\0");
floats(INF, "IN");
floats(-INF, "");
floats(NAN, "NAN");
floats(1.5, "INF");
echo INF == "INF" ? "1" : "0", "-INF" == -INF ? "1" : "0", INF != "INF" ? "1" : "0", "\n";
"#
    );
    let mut expected = expected_lines(&[
        true, true, true, false, false, false, false, false, false, false, false,
    ]);
    expected.push_str("110\n");
    assert_eq!(compile_and_run(&source), expected);
}

/// `in_array()`, `array_search()`, `switch` and container equality share the exact rule.
#[test]
fn test_loose_eq_int_numeric_string_in_membership_switch_and_containers() {
    let out = compile_and_run(
        r#"<?php
class Box { public function __construct(public mixed $v) {} }
function typed(int $n, string $s): void {
    var_dump(in_array($n, ["x", $s]), in_array($s, [7, $n]), in_array($n, [$s, 1.5]), in_array($s, [$n, 1.5]));
}
function boxed(mixed $n, mixed $s): void {
    var_dump(in_array($n, ["x", $s]), array_search($s, [7, $n]), [$n] == [$s], new Box($n) == new Box($s));
    switch ($n) { case $s: echo "hit\n"; break; default: echo "miss\n"; }
}
typed(9007199254740993, "9007199254740992");
typed(9007199254740993, "9007199254740993");
typed(5, "5\0");
typed(5, "5.0");
boxed(9007199254740993, "9007199254740992");
boxed(9007199254740993, "9007199254740993");
boxed(5, "5\0");
"#,
    );
    let (no, yes) = ("bool(false)\n", "bool(true)\n");
    let miss = format!("{}miss\n", no.repeat(4));
    let hit = format!("{yes}int(1)\n{}hit\n", yes.repeat(2));
    let expected = [no.repeat(4), yes.repeat(4), no.repeat(4), yes.repeat(4), miss.clone(), hit, miss].concat();
    assert_eq!(out, expected);
}
