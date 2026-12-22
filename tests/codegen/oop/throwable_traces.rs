//! Purpose:
//! Regression tests for the stack an exception keeps from its creation: `getTrace()`,
//! `getTraceAsString()`, `__toString()` and the report of an uncaught exception.
//!
//! Called from:
//! - `cargo test` through Rust's test harness.
//!
//! Key details:
//! - Every expected output was produced by PHP 8.5; fixtures cut the directory out of file names,
//!   and the source always starts on line 1 of `test.php`.

use super::*;

/// The text of a trace writes every kind of value, and the arguments actually passed.
#[test]
fn test_trace_text_formats_every_argument() {
    let out = compile_and_run(
        r##"<?php
namespace App;
enum Suit { case H; }
class S {
    static function mk(...$a) { return new \RuntimeException('mk'); }
    function __invoke($x) { throw new \LogicException('inv'); }
    function __call($n, $a) { throw new \LogicException($n); }
}
function sum(int $a, &$r, ?S $s = null, $f = 1.0) { throw new \LogicException('sum'); }
function show(\Throwable $t) { echo str_replace(__DIR__ . '/', '', $t->getTraceAsString()), "\n--\n"; }
$r = "a\n\t\\é long string";
try { sum(1, $r); } catch (\Exception $e) { show($e); }
try { sum(1, $r, new S, 2.0); } catch (\Exception $e) { show($e); }
show(S::mk(1, 1.0, 1e100, NAN, -0.0, null, false, Suit::H, STDIN, [1], fn() => 1, new \stdClass));
try { (new S)(3); } catch (\Exception $e) { show($e); }
try { (new S)->foo(1, 2); } catch (\Exception $e) { show($e); }
"##,
    );
    assert_eq!(
        out,
        r##"#0 test.php(12): App\sum(1, 'a\n\t\\\xC3\xA9 long str...')
#1 {main}
--
#0 test.php(13): App\sum(1, 'a\n\t\\\xC3\xA9 long str...', Object(App\S), 2.0)
#1 {main}
--
#0 test.php(14): App\S::mk(1, 1.0, 1.0E+100, NAN, -0.0, NULL, false, App\Suit::H, Resource id #1, Array, Object(Closure), Object(stdClass))
#1 {main}
--
#0 test.php(15): App\S->__invoke(3)
#1 {main}
--
#0 test.php(16): App\S->__call('foo', Array)
#1 {main}
--
"##
    );
}

/// `(string) $e` prints every previous exception, oldest first, with the stack each was created on.
#[test]
fn test_exception_text_prints_the_chain() {
    let out = compile_and_run(
        r##"<?php
class Own extends Exception { public function __toString(): string { return 'own ' . $this->getMessage(); } }
function deep(int $n) { if ($n === 0) { throw new LogicException('deep'); } deep($n - 1); }
function wrap() { try { deep(1); } catch (LogicException $e) { throw new RuntimeException('outer', 5, $e); } }
function text(Throwable $e): string { return str_replace(__DIR__ . '/', '', (string) $e); }
try { wrap(); } catch (Exception $e) { echo text($e), "\n"; }
try { throw new Own('a', 0, $e); } catch (Own $o) { echo $o, ' ', $o->getPrevious() === $e ? 'same' : 'other', "\n"; }
$made = new Exception('');
function raise($e) { throw $e; }
try { raise($made); } catch (Exception $e) { echo text($e), "\n"; }
"##,
    );
    assert_eq!(
        out,
        r##"LogicException: deep in test.php:3
Stack trace:
#0 test.php(3): deep(0)
#1 test.php(4): deep(1)
#2 test.php(6): wrap()
#3 {main}

Next RuntimeException: outer in test.php:4
Stack trace:
#0 test.php(6): wrap()
#1 {main}
own a same
Exception in test.php:8
Stack trace:
#0 {main}
"##
    );
}

/// Frames show dynamic constructors, reflected calls, and the current value of a changed parameter.
#[test]
fn test_trace_frames_name_constructors_and_changed_arguments() {
    let out = compile_and_run(
        r##"<?php
class A {
    public function __construct(public int $n) { if ($n > 1) { throw new Exception('ctor'); } }
    public static function make($n) { return new static($n); }
}
function changed($x, $y) { $x = (string) $x; unset($y); throw new Exception('m' . $x); }
function walk() { yield 1; throw new Exception('gen'); }
$name = 'A';
foreach ([fn() => new $name(2), fn() => A::make(3), fn() => (new ReflectionClass('A'))->newInstance(4), fn() => changed(true, 5), function () { foreach (walk() as $v) {} }] as $i => $f) {
    try { $f(); } catch (Exception $e) {
        $frame = $e->getTrace()[0];
        echo $i, ' ', count($e->getTrace()), ' ', $frame['class'] ?? '-', $frame['type'] ?? ' ', $frame['function'], ' ', $frame['line'] ?? 'none', ' ', json_encode($frame['args']), "\n";
    }
}
"##,
    );
    assert_eq!(
        out,
        r##"0 2 A->__construct 9 [2]
1 3 A->__construct 4 [3]
2 3 A->__construct none [4]
3 2 - changed 9 ["1",null]
4 2 - walk 9 []
"##
    );
}

/// A loop condition written before the variable can become null still sees the null.
#[test]
fn test_null_checks_in_object_loops() {
    let out = compile_and_run(
        r##"<?php
class N { public ?N $next = null; public string $m = 'x'; function next(): ?N { return $this->next; } }
function a(N $e) { $c = $e; while ($c !== null) { echo $c->m; $c = $c->next(); } echo "|"; }
function b(N $e) { $c = $e; while (null !== $c) { echo $c->m; $c = $c->next; } echo "|"; }
function c(N $e) { for ($c = $e; $c !== null; $c = $c->next()) { echo $c->m; } echo $c === null ? "null\n" : "set\n"; }
$a = new N; $a->next = new N;
a($a); b($a); c($a);
"##,
    );
    assert_eq!(
        out,
        r##"xx|xx|xxnull
"##
    );
}

/// The stack of a generator continues in the code that resumed it.
#[test]
fn test_traces_cross_generators() {
    let out = compile_and_run(
        r##"<?php
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s));
function gen() { yield 1; debug_print_backtrace(); throw new Exception('gen'); }
function both() { yield from gen(); }
function direct() { foreach (gen() as $v) {} }
function nested() { foreach (both() as $v) {} }
foreach (['direct', 'nested'] as $n) { try { $n(); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; } }
"##,
    );
    assert_eq!(
        out,
        r##"#0 test.php(5): gen()
#1 test.php(7): direct()
#0 test.php(5): gen()
#1 test.php(7): direct()
#2 {main}
#0 test.php(4): gen()
#1 test.php(6): both()
#2 test.php(7): nested()
#0 test.php(4): gen()
#1 test.php(6): both()
#2 test.php(7): nested()
#3 {main}
"##
    );
}

/// A reflected call with too few arguments fails inside the function it names.
#[test]
fn test_reflected_arity_errors_start_in_the_callee() {
    let out = compile_and_run(
        r##"<?php
class T { public function two($a, $b) {} public static function one($a) {} }
function f($a) {}
foreach ([fn() => (new ReflectionMethod('T', 'two'))->invoke(new T, 1), fn() => (new ReflectionMethod('T', 'one'))->invokeArgs(null, []), fn() => (new ReflectionFunction('f'))->invoke()] as $call) {
    try { $call(); } catch (ArgumentCountError $e) {
        $frame = $e->getTrace()[0];
        echo $e->getLine(), ' ', $frame['class'] ?? '', $frame['type'] ?? '', $frame['function'], ' ', count($frame['args']), ' ', isset($frame['line']) ? 'line' : 'internal', "\n";
    }
}
"##,
    );
    assert_eq!(
        out,
        r##"2 T->two 1 internal
2 T::one 0 internal
3 f 0 internal
"##
    );
}

/// Traces die with their exceptions, whether caught, rethrown, wrapped or dropped by `finally`.
#[test]
fn test_exception_traces_do_not_leak() {
    let out = compile_and_run_with_heap_debug(
        r##"<?php
class My extends Exception { public $o; function __construct($m, $p = null) { $this->o = new stdClass; parent::__construct($m, 0, $p); } }
function g(array $a, $s) { $s .= 'x'; throw new My('boom', new LogicException('inner')); }
function run() {
    try { g([1, new stdClass], 'abc'); } catch (Exception $e) {
        return strlen("$e") + count($e->getTrace()) + strlen($e->getTraceAsString()) + strlen($e->getPrevious());
    }
}
$t = 0;
for ($i = 0; $i < 50; $i++) { $t += run() > 0 ? 1 : 0; }
try { try { run(); throw new Exception('q'); } finally { $k = new Error('z'); } } catch (Exception $e) { $m = $e; unset($e, $k); }
echo $t, $m->getTraceAsString(), "\n";
unset($m);
"##,
    );
    assert!(out.success, "stderr={}", out.stderr);
    assert_eq!(out.stdout, "50#0 {main}\n");
    assert!(out.stderr.contains("leak summary: clean"), "{}", out.stderr);
}

/// The report of an uncaught exception prints the stack of every exception in the chain.
#[test]
fn test_uncaught_chain_keeps_each_creation_stack() {
    let out = compile_and_run_capture(
        r##"<?php
function outer($x) { try { throw new LogicException('in'); } catch (Exception $e) { raise(new RuntimeException('out', 5, $e)); } }
function raise($e) { throw $e; }
outer([1]);
"##,
    );
    assert!(!out.success);
    let report = out.stdout.lines().map(|line| {
        // Every path ends in the fixture's own name.
        match (line.find('/'), line.rfind("test.php")) {
            (Some(from), Some(to)) if from < to => format!("{}{}", &line[..from], &line[to..]),
            _ => line.to_string(),
        }
    });
    assert_eq!(
        report.collect::<Vec<_>>().join("\n").trim(),
        r##"Fatal error: Uncaught LogicException: in in test.php:2
Stack trace:
#0 test.php(4): outer(Array)
#1 {main}

Next RuntimeException: out in test.php:2
Stack trace:
#0 test.php(4): outer(Array)
#1 {main}
  thrown in test.php on line 2"##
    );
}
