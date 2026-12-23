//! Purpose:
//! Regression tests for program globals used by reference, at top level and inside functions.
//!
//! Called from:
//! - `cargo test` through the runtime-GC codegen test tree.
//!
//! Key details:
//! - A by-reference global's symbol owns a managed reference cell; every alias, element, capture
//!   and callee must observe one value, and the heap must be clean at exit.
//! - Expected output is what PHP 8.3 prints for the same program.

use crate::support::*;

/// Compiles and runs one program with heap debugging and requires PHP's output and a clean heap.
fn assert_output_and_clean_heap(source: &str, expected: &str) {
    let out = compile_and_run_with_heap_debug(source);
    assert!(out.success, "program failed for {source}\nstderr: {}", out.stderr);
    assert_eq!(out.stdout, expected, "{source}");
    assert!(
        out.stderr.contains("HEAP DEBUG: leak summary: clean"),
        "{source}\nstderr: {}", out.stderr
    );
}

/// A top-level by-reference argument reaches the global other functions read.
#[test]
fn test_main_global_by_ref_argument_reaches_other_functions() {
    assert_output_and_clean_heap(
        r#"<?php
function inc(&$a) { $a += 2; }
function show() { global $x; echo $x, "|"; }
class K {
    function m(mixed &$a) { $a .= "m"; }
    static function s(&$a) { $a .= "s"; }
    function __construct(&$a) { $a .= "c"; }
}
$x = 0; inc($x); show();
$x = 5; inc($x); show(); echo $x, "|";
$x = "v"; $k = new K($x); $k->m($x); K::s($x); show();
$f = function (&$a) { $a = "f"; }; $f($x); show();
$x = 1; $n = "inc"; $n($x); show();
"#,
        "2|7|7|vcms|f|3|",
    );
}

/// Inside a function, a `global` name passed by reference writes the global.
#[test]
fn test_function_global_by_ref_argument_writes_the_global() {
    assert_output_and_clean_heap(
        r#"<?php
function inc(&$a) { $a += 2; }
class K { function m(mixed &$a) { $a += 1; } static function s(&$a) { $a += 1; } }
function g() {
    global $x;
    inc($x); echo $x, "|";
    $k = new K; $k->m($x); K::s($x); echo $x, "|";
    $f = function (&$a) { $a *= 2; }; $f($x); echo $x, "|";
}
$x = 1; g(); echo $x;
"#,
        "3|5|10|10",
    );
}

/// Array and object globals keep one container across callee and caller writes.
#[test]
fn test_global_containers_by_reference() {
    assert_output_and_clean_heap(
        r#"<?php
class Box { public $n = 1; }
function add(array &$a, $v) { $a[] = $v; }
function key2(&$h) { $h["k"]["n"] = 3; }
function fresh(&$o) { $o = new Box; $o->n = 7; }
function show() { global $x, $h, $o; echo implode(",", $x), json_encode($h), $o->n, "|"; }
function g() { global $x, $h, $o; add($x, "g"); key2($h); $h["z"] = 1; $o->n++; }
$x = ["a"]; $h = ["q" => 1]; fresh($o);
for ($i = 0; $i < 20; $i++) { add($x, "s" . $i); }
sort($x); $x = [$x[0]]; add($x, "b"); show(); g(); show();
"#,
        "a,b{\"q\":1}7|a,b,g{\"q\":1,\"k\":{\"n\":3},\"z\":1}8|",
    );
}

/// `$q[0] = &$x`, `[&$x]` and `call_user_func_array($f, [&$x])` crashed on a shared global.
#[test]
fn test_global_reference_stored_in_arrays() {
    assert_output_and_clean_heap(
        r#"<?php
function show() { global $x; echo $x, "|"; }
function inc(&$a) { $a += 2; }
$x = 1; $q = []; $q[0] = &$x; $q[0] = 9; show();
$x = 4; echo $q[0], "|";
$p = [&$x, "k" => &$x]; $p["k"] = 8; show(); echo $p[0], $q[0], "|";
$f = "inc"; call_user_func_array($f, [&$x]); show();
unset($q, $p); $x = 2; show();
function g() { global $x; $q = [&$x]; $q[0] = "g"; call_user_func_array("cat", [&$x]); }
function cat(&$a) { $a .= "c"; }
g(); show();
"#,
        "9|4|8|88|10|2|gc|",
    );
}

/// `call_user_func_array` through an opaque name keeps PHP's result for a typed parameter.
#[test]
fn test_global_typed_parameter_through_call_user_func_array() {
    assert_output_and_clean_heap(
        r#"<?php
function f(int &$a) { $a += 2; }
function show() { global $x; echo $x, "|"; }
function g() { global $x; $f = "f"; call_user_func_array($f, [&$x]); }
$x = 1; $f = "f"; call_user_func_array($f, [&$x]); show(); g(); show(); echo $x;
"#,
        "3|5|5",
    );
}

/// Aliases, captures, properties, static properties and `$GLOBALS` share the global's cell.
#[test]
fn test_global_aliases_share_one_cell() {
    assert_output_and_clean_heap(
        r#"<?php
class A { public $v; public static $p; function __construct(&$a) { $this->v = &$a; } }
function show() { global $x; echo $x, "|"; }
function make() { global $x; return function () use (&$x) { $x++; return $x; }; }
$x = 1; $y = &$x; $y = 2; show();
$f = make(); $f(); show(); $x = 10; echo $f(), "|";
$o = new A($x); $o->v = "q"; show(); $x = "w"; echo $o->v, "|";
$r = &$GLOBALS["x"]; $r = 6; echo $y, $o->v, "|"; show();
A::$p = &$x; A::$p = 5; show(); $x = 7; echo A::$p;
"#,
        "2|3|11|q|w|66|6|5|7",
    );
}

/// Main's `unset` and by-reference rebinding move the global; a function's only move its local.
#[test]
fn test_global_unset_and_rebinding() {
    assert_output_and_clean_heap(
        r#"<?php
function show() { global $x; echo $x ?? "null", "|"; }
function inc(&$a) { $a++; }
$x = 1; inc($x); $y = &$x; unset($x); show(); echo $y, "|";
$x = 5; inc($x); show(); echo $y, "|";
$z = 3; $x = &$z; show(); $z = 4; show();
function local($c) { global $x; $n = 5; if ($c) { $x = &$n; } $x = 7; echo $n, "|"; }
local(true); show(); local(false); show(); echo $z, "|";
function drop() { global $x; unset($x); $x = 8; inc($x); echo $x, "|"; }
drop(); show();
"#,
        "null|2|6|2|3|4|7|4|5|7|7|9|7|",
    );
}

/// `foreach` by reference over globals keeps the value variable and the container shared.
#[test]
fn test_global_foreach_by_reference() {
    assert_output_and_clean_heap(
        r#"<?php
function show() { global $x, $v; echo implode(",", $x), "/", $v ?? "null", "|"; }
$x = ["a", "b"];
foreach ($x as $k => &$v) { $v .= $k; show(); }
$v = "last"; show(); unset($v); show();
function g() { global $x; foreach ($x as &$e) { $e .= "g"; } }
g(); show();
"#,
        "a0,b/a0|a0,b1/b1|a0,last/last|a0,last/null|a0g,lastg/null|",
    );
}

/// Two by-reference globals swap, a throwing callee keeps its write, recursion accumulates.
#[test]
fn test_global_reference_swap_throw_and_recursion() {
    assert_output_and_clean_heap(
        r#"<?php
function swap(&$a, &$b) { $t = $a; $a = $b; $b = $t; }
function show() { global $x, $y; echo $x, $y, "|"; }
function boom(&$a) { $a = "t" . $a; throw new Exception("e"); }
function inc(&$a) { $a++; }
function rec($n) { global $c; if ($n == 0) { return; } inc($c); rec($n - 1); }
$x = "a"; $y = "b"; swap($x, $y); show();
function g() { global $x, $y; swap($x, $y); try { boom($x); } finally { echo "f"; } }
try { g(); } catch (Exception $e) { show(); }
$c = 0; rec(20); echo $c;
"#,
        "ba|ftab|20",
    );
}

/// The replaced value's destructor runs after the new value is visible.
#[test]
fn test_global_reference_destructor_order() {
    assert_output_and_clean_heap(
        r#"<?php
class D {
    public $n;
    function __construct($n) { $this->n = $n; }
    function __destruct() { global $x; echo "~", $this->n, is_int($x) ? "i" : "o", "|"; }
}
function set(&$o, $v) { $o = $v; }
set($x, new D(1)); set($x, new D(2)); $x = 3; echo "end";
"#,
        "~1o|~2i|end",
    );
}

/// `eval` reads and writes the shared value of a by-reference global.
#[test]
fn test_global_reference_with_eval() {
    assert_output_and_clean_heap(
        r#"<?php
function inc(&$a) { $a++; }
function show() { global $x; echo $x, "|"; }
function g() { global $x; inc($x); eval('$x = $x + 5;'); echo $x, "|"; inc($x); }
$x = 1; g(); show();
eval('$x = $x + 5;'); inc($x); show();
"#,
        "7|8|14|",
    );
}

/// `$argc` and `$argv` start inside a reference cell when the program binds them by reference.
#[test]
fn test_process_globals_by_reference() {
    assert_output_and_clean_heap(
        r#"<?php
function inc(&$a) { $a++; }
function add(array &$a) { $a[] = "z"; }
function g() { global $argc, $argv; echo $argc, count($argv), "|"; inc($argc); add($argv); }
g(); echo $argc, count($argv), "|"; add($argv); $n = &$argc; $n++; g();
"#,
        "11|22|33|",
    );
}

/// `unset($GLOBALS['x'])` in a function leaves aliases alone, and main follows the new global.
#[test]
fn test_function_unset_of_a_referenced_global() {
    assert_output_and_clean_heap(
        r#"<?php
class D { function __construct(public $n) {} function __destruct() { echo "~", $this->n; } }
function show() { global $x; echo json_encode($x), "|"; }
function drop() { unset($GLOBALS['x']); echo "d"; }
function set(&$a, $v) { $a = $v; }
function own() { global $x; $r = &$x; unset($GLOBALS['x']); $x = 7; echo $r, "|"; }
$x = 1; $r = &$x; drop(); echo json_encode(isset($x)); $x = 2; show(); echo $r, "|";
set($x, 3); show(); own(); echo json_encode(isset($x)), "|";
set($x, new D("a")); drop(); show();
for ($i = 0; $i < 3; $i++) { $x = new D($i); $q = [&$x]; drop(); echo isset($x) ? "set" : "un"; }
echo "end";
"#,
        "dfalse2|1|3|7|false|~adnull|dun~0dun~1dunend~2",
    );
}

/// A destructor that unsets globals during main's cleanup never writes to a retired frame.
#[test]
fn test_global_unset_by_a_destructor_at_exit() {
    assert_output_and_clean_heap(
        r#"<?php
class D { function __destruct() { unset($GLOBALS['x']); unset($GLOBALS['o']); echo "D"; } }
function touch_it(&$a) {}
$x = [5]; touch_it($x); $o = new D; touch_it($o); $p = new D; echo "end";
"#,
        "endDD",
    );
}

/// After `unset($x)` a function's name is a plain local, so later writes miss the global.
#[test]
fn test_function_unset_of_a_global_declaration() {
    assert_output_and_clean_heap(
        r#"<?php
function g() { global $x; unset($x); echo json_encode(isset($x)); $x = 7; echo $x, "|"; }
function h($again) { global $x; if ($again) { unset($x); } $x = 8; }
$x = 5; g(); echo $x, "|"; h($argc > 0); echo $x, "|"; h($argc > 9); echo $x;
"#,
        "false7|5|5|8",
    );
}

/// `eval` follows the binding the name has when it runs, not the one `global` gave it.
#[test]
fn test_global_rebinding_with_eval() {
    assert_output_and_clean_heap(
        r#"<?php
function bind($code, $away) {
    global $x;
    $y = json_decode("1");
    if ($away) { $x = &$y; } else { $r = &$x; }
    eval($code);
    echo $x, ",", $y, "|";
}
function literal() { global $x; $y = json_decode("1"); $x = &$y; eval('$x = 9;'); echo $x, $y, "|"; }
function gone($code) { global $x; unset($x); eval($code); echo $x, "|"; }
function drop() { unset($GLOBALS['x']); }
function show() { global $x; echo json_encode($x), "|"; }
$code = $argc > 0 ? '$x = ($x ?? 0) + 9;' : '';
$x = 5; $s = &$x;
bind($code, $argc > 0); echo $x, "|"; bind($code, $argc > 9); echo $x, $s, "|";
literal(); gone($code); echo $x, "|";
eval($argc > 0 ? 'drop();' : ''); echo json_encode(isset($x)), $s, "|"; $x = 3; show();
eval($argc > 0 ? 'unset($x);' : ''); show(); $x = 4; show(); echo $s;
"#,
        "10,10|5|14,1|1414|99|9|14|false14|3|null|4|14",
    );
}

/// `eval` reads a name that `unset()` just removed from a reference set as undefined.
#[test]
fn test_eval_after_unset_of_a_reference() {
    assert_output_and_clean_heap(
        r#"<?php
function g($code) {
    $q = json_decode("5"); $x = &$q; unset($x); eval($code);
    echo json_encode($x ?? null), $q, "|";
}
g($argc > 0 ? '$x = isset($x) ? "set" : 9;' : ''); g($argc > 0 ? '$z = 1;' : '');
"#,
        "95|null5|",
    );
}

/// `=& $GLOBALS['x']` at the top level aliases the global without taking over its name, and a
/// global rebound that way moves for every function.
#[test]
fn test_top_level_reference_to_a_globals_entry() {
    assert_output_and_clean_heap(
        r#"<?php
function drop() { unset($GLOBALS['x']); }
function show() { global $x, $y; echo json_encode([$x, $y]), "|"; }
$x = 1; $y = 2; $r = &$GLOBALS['x']; $r = 4; show();
drop(); echo json_encode(isset($x)), $r; $x = 5; show(); echo $r, "|";
$x = &$GLOBALS['y']; $x = 3; show(); echo $y;
drop(); $x = 8; show(); $x = &$GLOBALS['x']; $x = 9; show();
"#,
        "[4,2]|false4[5,2]|4|[3,3]|3[8,3]|[9,3]|",
    );
}
