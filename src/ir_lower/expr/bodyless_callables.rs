//! Purpose:
//! Builds the first-class callables of methods the backend implements inline, which have no
//! symbol a callable descriptor could point at.
//!
//! Called from:
//! - `super::scoped_values` for `Enum::cases(...)`, `$exception->getMessage(...)`,
//!   `$generator->current(...)` and the like.
//!
//! Key details:
//! - The callable is a closure over an ordinary call, so the call keeps its usual lowering.
//! - Every throwable accessor but `__toString` is final in PHP, so binding by name reaches the
//!   right method; `__toString` is wrapped only where no class overrides it.
//! - The receiver is evaluated once, when the callable is created.

use crate::ir_lower::context::{LoweredValue, LoweringContext};
use crate::names::php_symbol_key;
use crate::parser::ast::{Expr, ExprKind, StaticReceiver, Stmt, StmtKind, TypeExpr};
use crate::span::Span;
use crate::types::PhpType;

/// The final accessors of `Exception` and `Error`.
const THROWABLE_ACCESSORS: [&str; 7] =
    ["getmessage", "getcode", "getprevious", "getfile", "getline", "gettrace", "gettraceasstring"];

/// Lowers `Enum::cases(...)`, `Enum::from(...)` or `Enum::tryFrom(...)`, or returns `None`.
pub(super) fn lower_enum_method_callable(
    ctx: &mut LoweringContext<'_, '_>,
    receiver: &StaticReceiver,
    method: &str,
    span: Span,
) -> Option<LoweredValue> {
    let key = php_symbol_key(method);
    if !matches!(key.as_str(), "cases" | "from" | "tryfrom") {
        return None;
    }
    let class = match receiver {
        StaticReceiver::Named(name) => name.as_canonical().trim_start_matches('\\').to_string(),
        StaticReceiver::Self_ | StaticReceiver::Static => ctx.current_class.clone()?,
        _ => return None,
    };
    // The backing type is what the call converts its argument to anyway.
    let backing = match &ctx.enums.get(&class)?.backing_type {
        Some(PhpType::Int) => TypeExpr::Int,
        _ => TypeExpr::Str,
    };
    let params = if key == "cases" {
        Vec::new()
    } else {
        vec![("value".to_string(), Some(backing), None, false)]
    };
    let args = params.iter().map(|_| variable("value", span)).collect();
    let call = Expr::new(
        ExprKind::StaticMethodCall { receiver: receiver.clone(), method: method.to_string(), args },
        span,
    );
    Some(lower_wrapper(ctx, params, Vec::new(), call, span))
}

/// Returns the parameters of a coroutine method that needs a wrapper, or `None` for any other.
///
/// `Fiber::resume` has a descriptor entry of its own; `Fiber::start` takes any number of
/// arguments, which only a direct call can stage.
fn coroutine_method_params(class: &str, method: &str) -> Option<Vec<(String, Option<TypeExpr>, Option<Expr>, bool)>> {
    let param = |name: &str, ty: TypeExpr| Some(vec![(name.to_string(), Some(ty), None, false)]);
    match (php_symbol_key(class).as_str(), php_symbol_key(method).as_str()) {
        ("fiber" | "generator", "throw") => {
            param("exception", TypeExpr::Named(crate::names::Name::unqualified("Throwable")))
        }
        ("generator", "send") => param("value", TypeExpr::Named(crate::names::Name::unqualified("mixed"))),
        ("fiber", "getreturn" | "isstarted" | "isrunning" | "issuspended" | "isterminated")
        | ("generator", "current" | "key" | "next" | "valid" | "rewind" | "getreturn") => Some(Vec::new()),
        _ => None,
    }
}

/// Returns the wrapper parameters of an instance method without a callable symbol.
pub(super) fn wrapped_method_params(
    ctx: &LoweringContext<'_, '_>,
    class: &str,
    method: &str,
) -> Option<Vec<(String, Option<TypeExpr>, Option<Expr>, bool)>> {
    let key = php_symbol_key(method);
    let inherited = || {
        let implementation = ctx.classes.get(class).and_then(|info| info.method_impl_classes.get(&key));
        implementation.is_none_or(|owner| matches!(owner.as_str(), "Exception" | "Error"))
    };
    let throwable = (THROWABLE_ACCESSORS.contains(&key.as_str()) || key == "__tostring" && inherited())
        && ["Exception", "Error"].iter().any(|base| super::property_access::class_extends_class(ctx, class, base));
    if throwable { Some(Vec::new()) } else { coroutine_method_params(class, method) }
}

/// Lowers the callable of a method implemented inline over an evaluated receiver, or returns `None`.
pub(super) fn lower_inline_method_callable(
    ctx: &mut LoweringContext<'_, '_>,
    receiver: LoweredValue,
    method: &str,
    span: Span,
) -> Option<LoweredValue> {
    let PhpType::Object(class) = ctx.builder.value_php_type(receiver.value).codegen_repr() else {
        return None;
    };
    let params = wrapped_method_params(ctx, &class, method)?;
    let args = params.iter().map(|(name, ..)| variable(name, span)).collect();
    // A closure takes over what a hidden temporary holds, so the slot is never released here.
    let name = ctx.declare_hidden_temp(PhpType::Mixed);
    super::merge_temps::store_value_into_temp(ctx, &name, PhpType::Mixed, receiver, span);
    let call = Expr::new(
        ExprKind::MethodCall { object: Box::new(variable(&name, span)), method: method.to_string(), args },
        span,
    );
    Some(lower_wrapper(ctx, params, vec![name], call, span))
}

/// Builds a variable read.
fn variable(name: &str, span: Span) -> Expr {
    Expr::new(ExprKind::Variable(name.to_string()), span)
}

/// Lowers `static function (params) use (captures) { return call; }`.
fn lower_wrapper(
    ctx: &mut LoweringContext<'_, '_>,
    params: Vec<(String, Option<TypeExpr>, Option<Expr>, bool)>,
    captures: Vec<String>,
    call: Expr,
    span: Span,
) -> LoweredValue {
    let closure = Expr::new(
        ExprKind::Closure {
            param_attributes: params.iter().map(|_| Vec::new()).collect(),
            params,
            variadic: None,
            variadic_by_ref: false,
            variadic_type: None,
            return_type: None,
            body: vec![Stmt::new(StmtKind::Return(Some(call)), span)],
            is_arrow: false,
            is_static: true,
            by_ref_return: false,
            captures,
            capture_refs: Vec::new(),
        },
        span,
    );
    super::lower_expr(ctx, &closure)
}
