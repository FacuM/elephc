//! Purpose:
//! Reflection reads that follow the running program: statics, hooks, magic reads, generators.
//!
//! Called from:
//! - `cargo test` through Rust's test harness.
//!
//! Key details:
//! - Every expected output was produced by PHP 8.5.

use super::*;

/// `getStaticVariables()` reads what the function last stored, shared by inherited methods.
#[test]
fn test_reflection_static_variables_report_their_current_value() {
    let out = compile_and_run(r##"<?php
function c() { static $n = 0; static $l = []; $n++; $l[] = $n; }
c(); c();
echo json_encode((new ReflectionFunction('c'))->getStaticVariables()), "\n";
class K {
    function m() { static $x = 5; $x *= 2; return $x; }
    static function s() { static $z; $z .= 'a'; }
}
class L extends K {}
echo json_encode((new ReflectionMethod('K', 'm'))->getStaticVariables()), "\n";
(new K)->m(); (new L)->m(); K::s();
echo json_encode((new ReflectionMethod('K', 'm'))->getStaticVariables());
echo json_encode((new ReflectionMethod('L', 'm'))->getStaticVariables());
echo json_encode((new ReflectionMethod('K', 's'))->getStaticVariables()), "\n";
$f = function () { static $q = 1; $q++; };
$f(); $f();
echo json_encode((new ReflectionFunction($f))->getStaticVariables()), "\n";
"##);
    assert_eq!(out, r##"{"n":2,"l":[1,2]}
{"x":5}
{"x":20}{"x":20}{"z":"a"}
{"q":3}
"##);
}

/// A static whose initializer needs the function to run reads as null until it does.
#[test]
fn test_reflection_static_variables_wait_for_dynamic_initializers() {
    let out = compile_and_run(r##"<?php
function make() { echo "made;"; return 7; }
function d() { static $a = make(); static $o = new stdClass; return $o; }
$r = new ReflectionFunction('d');
var_dump($r->getStaticVariables());
$o = d();
$now = $r->getStaticVariables();
var_dump($now['a'], $now['o'] === $o);
"##);
    assert_eq!(out, r##"array(2) {
  ["a"]=>
  NULL
  ["o"]=>
  NULL
}
made;int(7)
bool(true)
"##);
}

/// A `set` hook may accept more than its property, and both reflectors say so.
#[test]
fn test_reflection_reports_the_written_set_hook_type() {
    let out = compile_and_run(r##"<?php
class T {
    public int $a { set(int|string $value) => (int) $value; }
    public int $b { set => $value; }
}
foreach (['a', 'b'] as $name) {
    $p = new ReflectionProperty('T', $name);
    echo $p->getType(), ' ', $p->getSettableType(), ' ';
    echo $p->getHook(PropertyHookType::Set)->getParameters()[0]->getType(), "\n";
}
"##);
    assert_eq!(out, r##"int string|int string|int
int int int
"##);
}

/// Reading a private property its constructor unset calls `__get()`, as in php-src bug #72174.
#[test]
fn test_reflection_property_read_reaches_magic_get_after_unset() {
    let out = compile_and_run(r##"<?php
class F {
    private $bar;
    private $kept = 'k';
    public function __construct() { unset($this->bar); }
    public function __get($n) { return "get:$n"; }
}
echo (new ReflectionProperty('F', 'bar'))->getValue(new F), ' ';
echo (new ReflectionProperty('F', 'kept'))->getValue(new F), "\n";
"##);
    assert_eq!(out, r##"get:bar k
"##);
}

/// Dumps print an anonymous class name up to its NUL byte; `get_class()` keeps all of it.
#[test]
fn test_dumps_cut_anonymous_class_names_at_the_nul() {
    let out = compile_and_run(r##"<?php
$o = new class { public $x = 1; };
$r = new ReflectionClass($o);
var_dump($o);
print_r($o);
var_dump(str_contains(get_class($o), "\0"), $r->isInstance($o), $r->getMethods());
class Q {}
var_dump(new Q);
print_r(new Q);
"##);
    assert_eq!(out, r##"object(class@anonymous)#1 (1) {
  ["x"]=>
  int(1)
}
class@anonymous Object
(
    [x] => 1
)
bool(true)
bool(true)
array(0) {
}
object(Q)#3 (0) {
}
Q Object
(
)
"##);
}

/// A generator method of an anonymous class resolves to its reflector.
#[test]
fn test_reflection_generator_names_an_anonymous_class_method() {
    let out = compile_and_run(r##"<?php
$o = new class { function a() { yield 1; } };
$g = $o->a();
$r = new ReflectionGenerator($g);
echo get_class($r->getFunction()), ' ', $r->getFunction()->getName(), ' ';
$g->current();
echo $r->getTrace()[0]['function'], ' ', $r->getThis() === $o ? 'same' : 'other', "\n";
"##);
    assert_eq!(out, r##"ReflectionMethod a a same
"##);
}

/// A body that only throws returns nothing to check; a short `set` still backs its property.
#[test]
fn test_throwing_hooks_and_arrow_functions_satisfy_their_types() {
    let out = compile_and_run(r##"<?php
class T {
    public string $a { get => throw new Exception("ga"); set => throw new Exception("sa"); }
    public string $v { get => throw new Exception("gv"); }
}
$t = new T;
$calls = [fn() => $t->a, function () use ($t) { $t->a = "x"; }, fn() => $t->v, fn(): string => throw new Exception("arrow")];
foreach ($calls as $call) {
    try { $call(); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
}
var_dump((new ReflectionProperty('T', 'a'))->isVirtual(), (new ReflectionProperty('T', 'v'))->isVirtual());
"##);
    assert_eq!(out, r##"ga
sa
gv
arrow
bool(false)
bool(true)
"##);
}

/// `$value::class` on `mixed` names the object or raises the engine's `TypeError`.
#[test]
fn test_class_name_of_a_mixed_value() {
    let out = compile_and_run(r##"<?php
function k(mixed $m): void {
    try { echo $m::class, "\n"; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
}
foreach ([new stdClass, 1, "s", null, [1], 1.5, function () {}] as $m) { k($m); }
"##);
    assert_eq!(out, r##"stdClass
Cannot use "::class" on int
Cannot use "::class" on string
Cannot use "::class" on null
Cannot use "::class" on array
Cannot use "::class" on float
Closure
"##);
}

/// `static` names the reflected class for `invoke()`, the declaring one for `getClosure()`.
#[test]
fn test_reflected_static_call_keeps_the_class_it_was_looked_up_in() {
    let out = compile_and_run(r##"<?php
class A { public static function b() { return static::class; } protected static function q() { return static::class . 'q'; } }
class B extends A {}
class C extends B { public static function b() { return 'c' . parent::b(); } }
foreach (['A', 'B', 'C'] as $c) {
    foreach (['b', 'q'] as $n) {
        $m = new ReflectionMethod($c, $n);
        echo $m->class, ' ', $m->invoke(null), ' ', $m->invokeArgs(null, []), ' ', $m->getClosure()(), "\n";
    }
}
echo ReflectionMethod::createFromMethodName('b::b')->invoke(null), "\n";
"##);
    assert_eq!(out, r##"A A A A
A Aq Aq Aq
A B B A
A Bq Bq Aq
C cC cC cC
A Cq Cq Aq
B
"##);
}

/// Internal parameters report the constant php-src writes as their default.
#[test]
fn test_internal_defaults_name_their_constants() {
    let out = compile_and_run(r##"<?php
foreach (['sort', 'str_pad', 'explode', 'round'] as $f) {
    foreach ((new ReflectionFunction($f))->getParameters() as $p) {
        if ($p->isDefaultValueAvailable() && $p->isDefaultValueConstant()) {
            echo $f, ' ', $p->getName(), ' ', $p->getDefaultValueConstantName(), "\n";
        }
    }
}
$p = (new ReflectionMethod('DateTimeZone', 'listIdentifiers'))->getParameters()[0];
var_dump($p->getDefaultValueConstantName(), $p->getDefaultValue());
echo $p, "\n";
$p = (new ReflectionObject(function ($b = 0) {}))->getMethod('__invoke')->getParameters()[0];
var_dump($p->isOptional(), $p->isDefaultValueAvailable());
"##);
    assert_eq!(out, r##"sort flags SORT_REGULAR
str_pad pad_type STR_PAD_RIGHT
explode limit PHP_INT_MAX
round mode RoundingMode::HalfAwayFromZero
string(17) "DateTimeZone::ALL"
int(2047)
Parameter #0 [ <optional> int $timezoneGroup = DateTimeZone::ALL ]
bool(true)
bool(false)
"##);
}

/// A virtual hooked property has no storage, so no dump lists it.
#[test]
fn test_dumps_leave_out_virtual_properties() {
    let out = compile_and_run(r##"<?php
class V {
    public string $v { get => "x"; }
    protected string $w { get => "y"; }
    public int $b = 1 { get => $this->b; }
    public string $u;
}
$v = new V;
var_dump($v);
print_r($v);
"##);
    assert_eq!(out, r##"object(V)#1 (1) {
  ["b"]=>
  int(1)
  ["u"]=>
  uninitialized(string)
}
V Object
(
    [b] => 1
)
"##);
}

/// `next()` starts a new generator, then resumes it.
#[test]
fn test_next_on_a_new_generator_leaves_its_first_yield() {
    let out = compile_and_run(r##"<?php
function three() { echo "[in]"; yield 1; yield 2; yield 3; }
$g = three(); $g->next(); echo $g->current(), "\n"; $g->next(); echo $g->current(), "\n";
foreach (three() as $x) { echo $x; }
echo "\n";
function one() { yield 1; }
$g = one(); $g->next(); var_dump($g->valid());
"##);
    assert_eq!(out, r##"[in]2
3
[in]123
bool(false)
"##);
}

/// `Foo &$x = null` accepts a call without the argument and a null variable.
#[test]
fn test_null_default_makes_a_by_reference_class_parameter_nullable() {
    let out = compile_and_run(r##"<?php
class Foo { public int $a = 1; }
function f(Foo &$x = null) { if ($x !== null) { $x->a = 5; } }
$q = new Foo; f($q); f(); echo $q->a, "\n";
$n = null; f($n); var_dump($n);
var_dump((new ReflectionFunction('f'))->getParameters()[0]->allowsNull());
"##);
    assert_eq!(out, r##"5
NULL
bool(true)
"##);
}

/// An argument of a wider class reaches a narrower parameter, or raises PHP's `TypeError`.
#[test]
fn test_wider_object_argument_is_checked_when_the_call_runs() {
    let out = compile_and_run(r##"<?php
interface HasArea { function area(): float; }
abstract class Shape {}
class Circle extends Shape implements HasArea {
    public function __construct(public float $r) {}
    function area(): float { return $this->r * 2; }
}
class Square extends Shape {}
class Holder {
    public function __construct(public ?Circle $c = null) {}
    static function s(Circle $c): float { return $c->r; }
}
function make(int $i): ?Shape { return $i === 0 ? null : ($i === 1 ? new Circle(2.5) : new Square); }
function sure(int $i): Shape { return $i === 1 ? new Circle(3.5) : new Square; }
function area(): HasArea { return new Circle(9.5); }
function r(Circle $c): float { return $c->r; }
function n(?Circle $c, int $k = 1): string { return $c === null ? "null" : "circle" . $c->r . $k; }
for ($i = 0; $i < 3; $i++) {
    foreach (['r', 'n', 'new', 'static', 'plain', 'local', 'named'] as $w) {
        try {
            $x = make($i);
            echo $w, $i, ":", match ($w) {
                'r' => r(make($i)),
                'n' => n(make($i), 4),
                'new' => (new Holder(make($i)))->c?->r ?? 'none',
                'static' => Holder::s(make($i)),
                'plain' => r(sure($i)),
                'local' => r($x),
                'named' => n(k: 7, c: make($i)),
            }, "\n";
        } catch (TypeError $e) { echo strstr($e->getMessage(), ', called', true), "\n"; }
    }
}
$s = sure(1);
echo r($s), r($s), n($s), r(area()), "\n";
function named(ReflectionNamedType $t): string { return $t->getName(); }
function z(int $a, int|string $b, $c) {}
foreach ((new ReflectionFunction('z'))->getParameters() as $p) {
    try { echo named($p->getType()), "\n"; } catch (TypeError $e) { echo "TypeError\n"; }
}
"##);
    assert_eq!(out, r##"r0:r(): Argument #1 ($c) must be of type Circle, null given
n0:null
new0:none
static0:Holder::s(): Argument #1 ($c) must be of type Circle, null given
plain0:r(): Argument #1 ($c) must be of type Circle, Square given
local0:r(): Argument #1 ($c) must be of type Circle, null given
named0:null
r1:2.5
n1:circle2.54
new1:2.5
static1:2.5
plain1:3.5
local1:2.5
named1:circle2.57
r2:r(): Argument #1 ($c) must be of type Circle, Square given
n2:n(): Argument #1 ($c) must be of type ?Circle, Square given
new2:Holder::__construct(): Argument #1 ($c) must be of type ?Circle, Square given
static2:Holder::s(): Argument #1 ($c) must be of type Circle, Square given
plain2:r(): Argument #1 ($c) must be of type Circle, Square given
local2:r(): Argument #1 ($c) must be of type Circle, Square given
named2:n(): Argument #1 ($c) must be of type ?Circle, Square given
3.53.5circle3.519.5
int
TypeError
TypeError
"##);
}

/// A dynamic property created through reflection is reported at the caller's line.
#[test]
fn test_prelude_writes_report_the_calling_line() {
    let out = compile_and_run(r##"<?php
class A { public $a; }
#[AllowDynamicProperties] class B { }
$b = new B; $b->dyn = 1;
set_error_handler(function (int $no, string $message, string $file, int $line): bool { echo $message, " @", $line, "\n"; return true; });
$p = new ReflectionProperty($b, 'dyn');
$p->setValue(new B, 1);
$a = new A; @$a->dyn = 1;
$p = new ReflectionProperty($a, 'dyn');
$p->setValue(new A, 1);
function w($p) {
    $p->setValue(new A, 2);
}
w($p);
"##);
    assert_eq!(out, r##"Creation of dynamic property A::$dyn is deprecated @8
Creation of dynamic property A::$dyn is deprecated @10
Creation of dynamic property A::$dyn is deprecated @12
"##);
}

/// `get_declared_classes()` gives the name `ReflectionClass` accepts.
#[test]
fn test_declared_classes_list_anonymous_classes_by_their_php_name() {
    let out = compile_and_run(r##"<?php
$anon = new class { };
foreach (get_declared_classes() as $c) {
    if (str_contains($c, "anonymous")) { var_dump($c === $anon::class, (new ReflectionClass($c))->isAnonymous()); }
}
"##);
    assert_eq!(out, r##"bool(true)
bool(true)
"##);
}

/// `getRawValue()` and `setRawValue()` use the property as the class of the object declares it.
#[test]
fn test_raw_property_access_follows_the_object_class() {
    let out = compile_and_run(r##"<?php
class Base {
    public $v { get => 'computed'; }
    public $w { set { } }
    public $plain = 'base';
}
class Child extends Base {
    public $v { get { echo "[get]"; return $this->v; } set { echo "[set]"; $this->v = $value; } }
    public $plain { get { echo "[get]"; return $this->plain; } set { echo "[set]"; $this->plain = $value; } }
}
foreach (['v', 'plain', 'w'] as $name) {
    foreach ([new Base, new Child] as $object) {
        $p = new ReflectionProperty(Base::class, $name);
        try { $p->setRawValue($object, 1); var_dump($p->getRawValue($object)); } catch (Error $e) { echo $e->getMessage(), "\n"; }
    }
}
#[AllowDynamicProperties] class Bag { }
$bag = new Bag; $bag->x = 1;
$p = new ReflectionProperty($bag, 'x');
var_dump($p->getValue($bag), @$p->getValue(new Bag), @$p->getRawValue(new Bag));
"##);
    assert_eq!(out, r##"Property Base::$v is read-only
int(1)
int(1)
int(1)
Must not write to virtual property Base::$w
Must not write to virtual property Child::$w
int(1)
NULL
NULL
"##);
}

/// A variable a loop rebound to a base object fails the narrower parameter at run time.
#[test]
fn test_object_replaced_by_a_loop_is_checked_when_it_is_passed() {
    let out = compile_and_run(r##"<?php
class Base {}
class D extends Base { public int $n = 5; public function __destruct() { echo "[d]"; } }
function needD(D $x): void { echo $x->n, "\n"; }
function run(Base $item, bool $throw): void {
    $e = new D();
    try { foreach ([$item] as $e) { if ($throw) { throw new Exception('t'); } } } catch (Exception $c) { }
    try { needD($e); } catch (TypeError $t) { echo get_class($t), "\n"; }
}
run(new Base, true); run(new Base, false); run(new D, true);
function late(): void {
    $e = new D();
    try { foreach ([new Base()] as $e) { throw new Exception('t'); } } catch (Exception $c) { needD($e); }
}
try { late(); } catch (TypeError $t) { echo "late\n"; }
"##);
    assert_eq!(out, r##"[d]TypeError
[d]TypeError
[d]5
[d][d]late
"##);
}

/// A write by name checks a `Closure` property, as one through its reflector does.
#[test]
fn test_closure_property_takes_a_value_known_at_run_time() {
    let out = compile_and_run(r##"<?php
class Box { public ?Closure $cb = null; public Closure $strict; public int $n = 0; }
function w(object $o, string $p, mixed $v): void { $o->$p = $v; }
$b = new Box; $f = fn($x) => $x + 1;
w($b, 'strict', $f); echo ($b->strict)(2), "\n";
try { w($b, 'strict', 5); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
w($b, 'cb', $f); echo ($b->cb)(2), "\n"; w($b, 'cb', null); var_dump($b->cb);
w($b, 'n', 7); echo $b->n, "\n";
for ($i = 0; $i < 3; $i++) { (new ReflectionProperty(Box::class, 'strict'))->setValue($b, fn($x) => $x * 2); }
echo ($b->strict)(4), "\n";
"##);
    assert_eq!(out, r##"3
Cannot assign int to property Box::$strict of type Closure
3
NULL
7
8
"##);
}
