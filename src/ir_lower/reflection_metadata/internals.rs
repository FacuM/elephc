//! Purpose:
//! Builds the records of builtin functions and of extensions from the shared contracts.
//!
//! Called from:
//! - `super::Builder::build()`.
//!
//! Key details:
//! - A builtin function is recorded only when the program spells its name, or when it can list
//!   an extension's functions; the whole catalog would dwarf the program.
//! - elephc-only surfaces are not PHP modules and never appear.

use std::collections::BTreeMap;

use elephc_builtin_contract::{BuiltinContract, DefaultSpec, ParamSpec, PhpModule, TypeSpec};

use crate::names::{php_symbol_key, Name, NameKind};
use crate::parser::ast::{Expr, ExprKind, StaticReceiver, TypeExpr};
use crate::span::Span;

use super::types::type_text;
use super::{Builder, Record, Value};

/// php-src 8.5.10's `reflection` extension class list, in declaration order.
pub(crate) const REFLECTION_CLASSES: &[&str] = &[
    "ReflectionException",
    "Reflection",
    "Reflector",
    "ReflectionFunctionAbstract",
    "ReflectionFunction",
    "ReflectionGenerator",
    "ReflectionParameter",
    "ReflectionType",
    "ReflectionNamedType",
    "ReflectionUnionType",
    "ReflectionIntersectionType",
    "ReflectionMethod",
    "ReflectionClass",
    "ReflectionObject",
    "ReflectionProperty",
    "ReflectionClassConstant",
    "ReflectionExtension",
    "ReflectionZendExtension",
    "ReflectionReference",
    "ReflectionAttribute",
    "ReflectionEnum",
    "ReflectionEnumUnitCase",
    "ReflectionEnumBackedCase",
    "ReflectionFiber",
    "ReflectionConstant",
    "PropertyHookType",
];

/// php-src 8.5.10's `standard` extension classes surfaced by `getClassNames()`.
pub(crate) const STANDARD_CLASSES: &[&str] = &[
    "AssertionError",
    "Directory",
    "RoundingMode",
    "StreamBucket",
    "__PHP_Incomplete_Class",
    "php_user_filter",
];

impl Builder<'_> {
    /// Returns extension records and the builtin function records the program can reach.
    pub(super) fn internal_records(&mut self, usage: &crate::prelude_prune::usage::Usage) -> Vec<(String, Value)> {
        let whole = (["getfunctions", "getclosure"].iter().any(|method| usage.methods.contains(*method))
            && usage.classes.contains("reflectionextension"))
            // The names this function returns are reflected through a runtime string.
            || usage.functions.contains("get_defined_functions");
        let mut out = Vec::new();
        let mut extensions: BTreeMap<PhpModule, [Vec<Value>; 3]> = BTreeMap::new();
        for contract in elephc_builtin_contract::contracts() {
            if contract.internal || contract.extension || !contract.module.is_php() {
                continue;
            }
            extensions.entry(contract.module).or_default()[0].push(Value::str(contract.name));
            let key = php_symbol_key(contract.name);
            if !whole && !usage.literals.contains(&key) && !usage.functions.contains(&key) {
                continue;
            }
            let record = self.builtin_function(contract);
            out.push((format!("{key}()"), record));
        }
        if whole || usage.literals.contains("extract") {
            let mut record = Record::default();
            record.set("n", Value::str("extract"));
            record.set("int", Value::Bool(true));
            record.set("ext", Value::str("standard"));
            self.engine_signature(&mut record, "extract", EXTRACT, Some("int".to_string()));
            out.push(("extract()".to_string(), record.finish()));
        }
        for class in elephc_builtin_contract::classes() {
            if !class.internal && !class.extension && class.module.is_php() {
                extensions.entry(class.module).or_default()[1].push(Value::str(class.name));
            }
        }
        for constant in elephc_builtin_contract::constants() {
            if constant.module.is_php() {
                extensions.entry(constant.module).or_default()[2].push(Value::str(constant.name));
            }
        }
        for module in PhpModule::ALL.iter().filter(|module| module.is_php()) {
            let Some([functions, classes, constants]) = extensions.remove(module) else { continue };
            // The order php-src registers them in; classes elephc adds nothing about are still named.
            let registered = match module {
                PhpModule::Reflection => REFLECTION_CLASSES,
                PhpModule::Standard => STANDARD_CLASSES,
                _ => &[],
            };
            let classes = registered
                .iter()
                .map(|name| Value::str(*name))
                .chain(classes.into_iter().filter(|class| {
                    !registered.iter().any(|name| *class == Value::str(*name))
                }))
                .collect();
            let mut record = Record::default();
            record.set("n", Value::str(module.registered_name()));
            record.set("f", Value::List(functions));
            record.set("c", Value::List(classes));
            record.set("k", Value::List(constants));
            out.push((format!("ext:{}", module.php_name()), record.finish()));
        }
        out
    }

    /// Builds one builtin function record from its contract.
    fn builtin_function(&mut self, contract: &BuiltinContract) -> Value {
        let mut record = Record::default();
        record.set("n", Value::str(contract.name));
        record.set("int", Value::Bool(true));
        record.set("ext", Value::str(contract.module.registered_name()));
        let required = contract.signature().required_param_count();
        if let Some(params) = engine_parameters(contract.name) {
            self.engine_signature(&mut record, contract.name, params, spec_type(contract.returns).as_ref().map(type_text));
            return record.finish();
        }
        let mut params = Vec::new();
        for (index, param) in contract.params.iter().enumerate() {
            params.push(self.builtin_parameter(contract, param, index >= required));
        }
        if let Some(name) = contract.variadic {
            let mut param = Record::default();
            param.set("n", Value::str(name));
            param.set("t", Value::str("mixed"));
            param.set("ref", Value::Bool(contract.variadic_by_ref));
            param.set("opt", Value::Bool(true));
            param.set("var", Value::Bool(true));
            params.push(param.finish());
        }
        record.set("req", Value::Int(required as i64));
        record.set("p", Value::List(params));
        record.set("ret", Value::opt_str(spec_type(contract.returns).as_ref().map(type_text)));
        record.set("byref", Value::Bool(contract.by_ref_return));
        record.set("var", Value::Bool(contract.variadic.is_some()));
        record.set("depr", Value::Bool(contract.deprecation.is_some()));
        record.finish()
    }

    /// Stores an engine signature in the record of its function.
    fn engine_signature(
        &mut self,
        record: &mut Record,
        function: &str,
        params: &[EngineParameter],
        returns: Option<String>,
    ) {
        let required = params.iter().filter(|param| param.required).count();
        let records = params.iter().map(|param| self.engine_parameter(function, param)).collect();
        record.set("req", Value::Int(required as i64));
        record.set("p", Value::List(records));
        record.set("ret", Value::opt_str(returns));
        record.set("var", Value::Bool(params.iter().any(|param| param.variadic)));
    }

    /// Builds the record of one engine-declared parameter.
    fn engine_parameter(&mut self, function: &str, param: &EngineParameter) -> Value {
        let mut record = Record::default();
        record.set("n", Value::str(param.name));
        record.set("t", Value::opt_str(param.ty.map(str::to_string)));
        record.set("ref", Value::Bool(param.prefer_ref || param.by_ref));
        record.set("prefer", Value::Bool(param.prefer_ref));
        record.set("opt", Value::Bool(!param.required));
        record.set("var", Value::Bool(param.variadic));
        record.set("it", Value::opt_str(param.default.map(str::to_string)));
        let constant = super::default_constants::default_constant(function, param.name);
        record.set("dc", Value::opt_str(constant.as_ref().map(|(_, name)| name.to_string())));
        if param.default.is_some() {
            // The only engine default below that names no constant is the empty string.
            let empty = || Expr::new(ExprKind::StringLiteral(String::new()), Span::dummy());
            let default = constant.map_or_else(empty, |(expr, _)| expr);
            record.set("dv", self.value(None, &default));
        }
        record.finish()
    }

    /// Builds one builtin parameter record, keeping the arginfo spelling of its default.
    fn builtin_parameter(&mut self, contract: &BuiltinContract, param: &ParamSpec, optional: bool) -> Value {
        let mut record = Record::default();
        record.set("n", Value::str(param.name));
        record.set("t", Value::opt_str(spec_type(param.ty).as_ref().map(type_text)));
        record.set("ref", Value::Bool(param.by_ref));
        record.set("prefer", Value::Bool(param.by_ref && contract.name == "array_multisort"));
        record.set("opt", Value::Bool(optional));
        if let Some(default) = param.default.filter(|_| optional) {
            let (expr, text, constant) = match super::default_constants::default_constant(contract.name, param.name) {
                Some((expr, name)) => (Some(expr), name.to_string(), Some(name.to_string())),
                None => spec_default(default),
            };
            if let Some(expr) = expr {
                record.set("dv", self.value(None, &expr));
            }
            record.set("it", Value::str(text));
            record.set("dc", Value::opt_str(constant));
        }
        record.finish()
    }
}

/// A parameter whose engine declaration the compiler's own signature cannot express.
struct EngineParameter {
    name: &'static str,
    ty: Option<&'static str>,
    default: Option<&'static str>,
    required: bool,
    variadic: bool,
    /// `prefer-ref`: a variable is passed by reference, any other value is accepted too.
    prefer_ref: bool,
    /// Only a variable is accepted, by reference.
    by_ref: bool,
}

/// A required array parameter, the base the declarations below vary.
const BY_VALUE: EngineParameter =
    EngineParameter { name: "array", ty: Some("array"), default: None, required: true, variadic: false, prefer_ref: false, by_ref: false };

/// `extract()` writes local variables named at run time, so it exists for reflection only.
const EXTRACT: &[EngineParameter] = &[
    EngineParameter { prefer_ref: true, ..BY_VALUE },
    EngineParameter { name: "flags", ty: Some("int"), default: Some("EXTR_OVERWRITE"), required: false, ..BY_VALUE },
    EngineParameter { name: "prefix", ty: Some("string"), default: Some("\"\""), required: false, ..BY_VALUE },
];

/// Returns the declared parameters of the functions the compiler types more narrowly than PHP.
fn engine_parameters(function: &str) -> Option<&'static [EngineParameter]> {
    const MULTISORT: &[EngineParameter] = &[
        EngineParameter { ty: None, prefer_ref: true, ..BY_VALUE },
        EngineParameter { name: "rest", ty: None, required: false, variadic: true, prefer_ref: true, ..BY_VALUE },
    ];
    const UNIQUE: &[EngineParameter] = &[
        BY_VALUE,
        EngineParameter { name: "flags", ty: Some("int"), default: Some("SORT_STRING"), required: false, ..BY_VALUE },
    ];
    const SORT: &[EngineParameter] = &[
        EngineParameter { by_ref: true, ..BY_VALUE },
        EngineParameter { name: "flags", ty: Some("int"), default: Some("SORT_REGULAR"), required: false, ..BY_VALUE },
    ];
    match function {
        "sort" | "rsort" | "asort" | "arsort" => Some(SORT),
        "array_multisort" => Some(MULTISORT),
        "array_unique" => Some(UNIQUE),
        _ => None,
    }
}

/// Converts a contract type to a declared type; `Untyped` positions have none.
fn spec_type(spec: TypeSpec) -> Option<TypeExpr> {
    let named = |name: &str| TypeExpr::Named(Name::unqualified(name));
    Some(match spec {
        TypeSpec::Int => TypeExpr::Int,
        TypeSpec::Float => TypeExpr::Float,
        TypeSpec::Str => TypeExpr::Str,
        TypeSpec::Bool => TypeExpr::Bool,
        TypeSpec::False => TypeExpr::False,
        TypeSpec::Void => TypeExpr::Void,
        TypeSpec::Object => named("object"),
        TypeSpec::Class(name) => named(name),
        TypeSpec::Untyped => return None,
        TypeSpec::True => named("true"),
        TypeSpec::Null => named("null"),
        TypeSpec::Array => named("array"),
        TypeSpec::Callable => named("callable"),
        TypeSpec::Mixed | TypeSpec::Ptr => named("mixed"),
        TypeSpec::Nullable(inner) => TypeExpr::Nullable(Box::new(spec_type(*inner)?)),
        TypeSpec::Union(members) => {
            TypeExpr::Union(members.iter().copied().filter_map(spec_type).collect())
        }
    })
}

/// Returns a contract default as an expression, its arginfo text, and the constant it names.
fn spec_default(spec: DefaultSpec) -> (Option<Expr>, String, Option<String>) {
    let expr = |kind| Some(Expr::new(kind, Span::dummy()));
    let constant = |name: &str| {
        (expr(ExprKind::ConstRef(Name::unqualified(name))), name.to_string(), Some(name.to_string()))
    };
    match spec {
        DefaultSpec::Null => (expr(ExprKind::Null), "null".into(), None),
        DefaultSpec::Int(value) => (expr(ExprKind::IntLiteral(value)), value.to_string(), None),
        DefaultSpec::Bool(value) => (expr(ExprKind::BoolLiteral(value)), value.to_string(), None),
        DefaultSpec::Float(value) => {
            (expr(ExprKind::FloatLiteral(value)), elephc_builtin_contract::reflection_format::float(value), None)
        }
        DefaultSpec::Str(value) => {
            let text = value
                .replace('\\', "\\\\")
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
                .replace('\0', "\\0")
                .replace('\u{b}', "\\v");
            (expr(ExprKind::StringLiteral(value.to_string())), format!("\"{text}\""), None)
        }
        DefaultSpec::IntMax => constant("PHP_INT_MAX"),
        DefaultSpec::ErrorAll => constant("E_ALL"),
        DefaultSpec::EmptyArray => (expr(ExprKind::ArrayLiteral(Vec::new())), "[]".into(), None),
        DefaultSpec::Constant(name) => constant(name),
        DefaultSpec::Expr(text) => (None, text.to_string(), None),
        DefaultSpec::ClassConstant { class, name } => {
            let receiver = StaticReceiver::Named(Name::from_parts(NameKind::FullyQualified, vec![class.to_string()]));
            let text = format!("{class}::{name}");
            (expr(ExprKind::ScopedConstantAccess { receiver, name: name.to_string() }), text.clone(), Some(text))
        }
    }
}
