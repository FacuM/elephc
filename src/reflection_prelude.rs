//! Purpose:
//! Injects the Reflection extension: ordinary PHP classes over compile-time declaration records.
//!
//! Called from:
//! - `crate::pipeline::compile()` and the test front ends through `inject_if_used`, after
//!   include resolution and before name resolution.
//!
//! Key details:
//! - Injection is pay-for-use: a program that never spells a reflector carries nothing, and
//!   declaration reachability drops the methods a program cannot call.
//! - The classes read `crate::ir_lower::reflection_metadata`, which writes the functions named
//!   with [`PLACEHOLDER_PREFIX`] once every declaration is lowered.
//! - Programs that reach `eval()` use the slot-populated classes of the checker instead, because
//!   interpreted code reads reflection objects through their slots.
//! - In those, attributes of a constant live on a hidden function named with
//!   [`CONSTANT_ATTRIBUTE_PREFIX`]; its metadata reports `Attribute::TARGET_CONSTANT`.

use crate::names::php_symbol_key;
use crate::parser::ast::{AttributeGroup, ExprKind, Program, Stmt, StmtKind, TypeExpr};
use crate::synthetic_class::*;

mod constant;
mod generated;

/// The prelude group id used by declaration reachability.
pub(crate) const PRELUDE_GROUP: &str = "reflection";

/// Names the hidden functions that carry the attributes of global constants.
pub(crate) const CONSTANT_ATTRIBUTE_PREFIX: &str = "__elephc_refl_constant_attributes_";

std::thread_local! {
    /// Whether the compile on this thread uses the PHP reflectors.
    static ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Returns whether this compile's reflectors are the prelude's PHP classes.
///
/// When false, the checker injects the older slot-populated classes, which programs that reach
/// the eval bridge still need: interpreted code reads reflection objects through their slots.
pub(crate) fn active() -> bool {
    ACTIVE.with(std::cell::Cell::get)
}

/// Selects the reflection model for the compile running on this thread.
pub(crate) fn set_active(active: bool) {
    ACTIVE.with(|cell| cell.set(active));
}

std::thread_local! {
    /// Whether the program can write a property through a reflector.
    static WRITES_PROPERTIES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Returns whether a reflector can store a value the checker does not see into a property.
///
/// Untyped properties then need storage that holds any PHP value.
pub(crate) fn writes_properties() -> bool {
    active() && WRITES_PROPERTIES.with(std::cell::Cell::get)
}

/// Records whether `program` names one of the reflector methods that write a property.
fn record_property_writes(usage: &crate::prelude_prune::usage::Usage) {
    let writes = ["setvalue", "setrawvalue", "setrawvaluewithoutlazyinitialization", "setstaticpropertyvalue"]
        .iter()
        .any(|name| usage.methods.contains(*name) || usage.literals.contains(*name));
    WRITES_PROPERTIES.with(|cell| cell.set(writes));
}

/// Prefix of the prelude functions whose bodies EIR lowering generates from the declarations.
pub(crate) const PLACEHOLDER_PREFIX: &str = "__elephc_refl_x_";

/// Prefix of the prelude functions lowered in place to one EIR operation.
pub(crate) const PRIMITIVE_PREFIX: &str = "__elephc_refl_op_";

/// Returns whether `name` is a prelude function whose source body is only a stub.
pub(crate) fn is_placeholder(name: &str) -> bool {
    active() && (name.starts_with(PLACEHOLDER_PREFIX) || name.starts_with(PRIMITIVE_PREFIX))
}

/// Returns the `Class::method` a checker's callee description names when the prelude implements it.
///
/// PHP implements these methods in C, so a wrong call is an exception at run time.
pub(crate) fn engine_method(description: &str) -> Option<&str> {
    let method = description.rsplit(' ').next()?.trim_matches('\'');
    let (class, _) = method.split_once("::")?;
    let reflection = active()
        && elephc_builtin_contract::lookup_class(class)
            .is_some_and(|class| class.module.registered_name() == "Reflection");
    reflection.then_some(method)
}

/// Returns whether the program wrote `stmt`, as opposed to a prelude parsed or built by the compiler.
pub(crate) fn is_program_source(stmt: &Stmt) -> bool {
    // Some preludes keep PHP's mode for their run-time checks and mark themselves with the
    // position of the opening tag, where no declaration can start.
    let opening_tag = (stmt.span.line, stmt.span.col) == (1, 1);
    stmt.source_mode != crate::source::SourceMode::Internal && stmt.span.is_from_source() && !opening_tag
}

/// Returns whether code outside the reflectors can run a function through one of them.
///
/// The reflectors' own bodies name `invoke()` and build a `ReflectionMethod` in every program
/// that reflects, so they say nothing about what the program does.
pub(crate) fn program_invokes_through_reflection(program: &[Stmt]) -> bool {
    let mut constructs = false;
    let mut invokes = false;
    for stmt in program {
        let name = match &stmt.kind {
            StmtKind::FunctionDecl { name, .. } | StmtKind::ClassDecl { name, .. } => name.trim_start_matches('\\'),
            _ => "",
        };
        let own = active()
            && !is_program_source(stmt)
            && (name.starts_with("Reflect") || name.starts_with("__elephc_refl") || name == "__elephc_invoke");
        if !own {
            let hazards = crate::optimize::reachability::usage::scan_stmt(stmt).hazards;
            constructs |= hazards.reflection_callable_class;
            invokes |= hazards.reflection_invoke_name;
        }
    }
    constructs && invokes
}

/// Collects the names the program itself spells, leaving out compiler preludes.
pub(crate) fn user_usage(program: &[Stmt]) -> crate::prelude_prune::usage::Usage {
    let source: Vec<Stmt> = program.iter().filter(|stmt| is_program_source(stmt)).cloned().collect();
    crate::prelude_prune::usage::collect(&source)
}

/// Folded names of the engine's attribute classes, which `newInstance()` reaches unnamed.
const ENGINE_ATTRIBUTES: [&str; 8] = [
    "allowdynamicproperties", "attribute", "delayedtargetvalidation", "deprecated", "nodiscard", "override",
    "returntypewillchange", "sensitiveparameter",
];

/// Returns the folded names of the class-likes a reflector of this program can be asked about.
///
/// Those are the ones the program declares, names or spells in a string; `None` stands for every
/// class-like, which a program that lists the declared classes can reach. Reflectors only used as
/// such are left out: reflecting them takes their name in a string or a `::class` read, or a
/// `ReflectionObject` over a reflector.
pub(crate) fn reflected_class_names(
    program: &[Stmt],
    usage: &crate::prelude_prune::usage::Usage,
) -> Option<std::collections::HashSet<String>> {
    let lists = ["get_declared_classes", "get_declared_interfaces"].iter().any(|name| usage.functions.contains(*name))
        || (usage.classes.contains("reflectionextension")
            && ["getclasses", "getclassnames", "__tostring"].iter().any(|name| usage.methods.contains(*name)));
    if lists {
        return None;
    }
    let mut names: std::collections::HashSet<String> =
        usage.literals.iter().map(|name| php_symbol_key(name)).collect();
    names.extend(
        usage
            .classes
            .iter()
            .map(|name| php_symbol_key(name))
            .filter(|name| usage.classes.contains("reflectionobject") || !name.starts_with("reflect")),
    );
    // An array cast makes a `stdClass` and a closure expression a `Closure`, both unnamed.
    names.extend(["stdclass", "closure"].map(str::to_string));
    if usage.methods.contains("newinstance") {
        names.extend(ENGINE_ATTRIBUTES.map(str::to_string));
    }
    collect_declared_classes(program, &mut names);
    Some(names)
}

/// Adds the folded names of the class-likes the program's own statements declare.
fn collect_declared_classes(program: &[Stmt], names: &mut std::collections::HashSet<String>) {
    for stmt in program {
        match &stmt.kind {
            StmtKind::ClassDecl { name, .. }
            | StmtKind::InterfaceDecl { name, .. }
            | StmtKind::TraitDecl { name, .. }
            | StmtKind::EnumDecl { name, .. } if is_program_source(stmt) => {
                names.insert(php_symbol_key(name.trim_start_matches('\\')));
            }
            StmtKind::NamespaceBlock { body, .. }
            | StmtKind::Synthetic(body)
            | StmtKind::IncludeOnceGuard { body, .. } => collect_declared_classes(body, names),
            StmtKind::If { then_body, elseif_clauses, else_body, .. } => {
                collect_declared_classes(then_body, names);
                elseif_clauses.iter().for_each(|(_, body)| collect_declared_classes(body, names));
                else_body.iter().for_each(|body| collect_declared_classes(body, names));
            }
            _ => {}
        }
    }
}

/// Adds the folded names of the functions the program's own statements declare.
pub(crate) fn collect_declared_functions(program: &[Stmt], names: &mut std::collections::HashSet<String>) {
    for stmt in program {
        match &stmt.kind {
            StmtKind::FunctionDecl { name, .. } if is_program_source(stmt) => {
                names.insert(php_symbol_key(name.trim_start_matches('\\')));
            }
            StmtKind::NamespaceBlock { body, .. }
            | StmtKind::Synthetic(body)
            | StmtKind::IncludeOnceGuard { body, .. } => collect_declared_functions(body, names),
            StmtKind::If { then_body, elseif_clauses, else_body, .. } => {
                collect_declared_functions(then_body, names);
                elseif_clauses.iter().for_each(|(_, body)| collect_declared_functions(body, names));
                else_body.iter().for_each(|body| collect_declared_functions(body, names));
            }
            _ => {}
        }
    }
}

/// One global constant the program declares with `const` or a literal `define()`.
struct UserConstant {
    name: String,
    /// `None` is the entry script, whose path only the runtime knows.
    file: Option<String>,
    attributes: Vec<AttributeGroup>,
}

/// Prepends the reflectors when `program` can name one, or returns it unchanged.
///
/// A program with `eval()` keeps the slot-populated classes and only receives
/// `ReflectionConstant`, which those lack.
pub fn inject_if_used(
    program: Program,
    force: bool,
    inventory: &mut crate::optimize::reachability::PreludeInventory,
) -> Program {
    set_active(false);
    crate::compiler_stack::with_compiler_stack(|| {
        // Every front end injects this prelude, so the smaller one below needs no call of its own.
        let program = crate::throwable_prelude::inject_if_used(program);
        if !crate::ir_lower::body_contains_eval_call(&program) {
            if !force && !crate::types::checker::program_names_reflection(&program) {
                return program;
            }
            let usage = crate::prelude_prune::usage::collect(&program);
            let mut declarations = declarations();
            if !reflects_coroutines(&program, &usage) {
                declarations = without_coroutines(declarations);
            }
            keep_named_builtin_runners(&mut declarations, &usage);
            set_active(true);
            record_property_writes(&usage);
            inventory.record_program(PRELUDE_GROUP, &declarations);
            declarations.extend(program);
            return declarations;
        }
        let usage = crate::prelude_prune::usage::collect(&program);
        let named = |name: &str| {
            let key = php_symbol_key(name);
            usage.classes.contains(&key) || usage.literals.contains(&key)
        };
        if !(force || named("ReflectionConstant")) || declares_class(&program, "ReflectionConstant") {
            return program;
        }
        let mut constants = Vec::new();
        collect_constants(&program, "", &mut constants);
        let extensions = ["getextension", "getextensionname"].iter().any(|method| usage.methods.contains(*method))
            || usage.dynamic_function_call;
        let mut declarations =
            with_synthetic_spans(|| internal_declarations(|| constant::declarations(&constants, extensions)));
        inventory.record_program(PRELUDE_GROUP, &declarations);
        declarations.extend(program);
        declarations
    })
}

/// Returns the reflectors, built once and copied into each program that uses them.
fn declarations() -> Program {
    static DECLARATIONS: std::sync::OnceLock<Program> = std::sync::OnceLock::new();
    DECLARATIONS.get_or_init(|| with_synthetic_spans(generated::declarations)).clone()
}

/// Builds the reflectors under the mode of ordinary PHP code.
///
/// They call methods on `mixed` values and pass `mixed` to typed parameters the way a program
/// does; the internal mode resolves both statically instead.
fn ordinary_declarations(build: impl FnOnce() -> Program) -> Program {
    use crate::source::{with_parse_mode, SourceMode, SourceProfile};
    let mut declarations = with_parse_mode(SourceProfile::new(SourceMode::Php), build);
    // A class without a position is one the checker built in, whose calls bind differently.
    for stmt in &mut declarations {
        stmt.span = crate::span::Span::synthetic();
    }
    declarations
}

/// Leaves the builtins the program never names out of the table `ReflectionFunction::invoke()` uses.
///
/// Pruning then drops the functions that ran them.
fn keep_named_builtin_runners(declarations: &mut Program, usage: &crate::prelude_prune::usage::Usage) {
    if usage.functions.contains("get_defined_functions") || usage.methods.contains("getfunctions") {
        return;
    }
    for stmt in declarations {
        let StmtKind::FunctionDecl { name, body, .. } = &mut stmt.kind else { continue };
        if name != "__elephc_refl_run" {
            continue;
        }
        for stmt in body {
            if let StmtKind::Switch { cases, .. } = &mut stmt.kind {
                cases.retain(|(labels, _)| {
                    labels.iter().any(|label| {
                        matches!(&label.kind, ExprKind::StringLiteral(name) if usage.literals.contains(name))
                    })
                });
            }
        }
    }
}

/// Leaves out what only `ReflectionGenerator` and `ReflectionFiber` use.
fn without_coroutines(mut declarations: Program) -> Program {
    const PARTS: [&str; 5] = ["coroutine", "op_trace", "delegates", "generator", "entry_file"];
    declarations.retain(|stmt| match &stmt.kind {
        StmtKind::ClassDecl { name, .. } => name != "ReflectionGenerator" && name != "ReflectionFiber",
        StmtKind::FunctionDecl { name, .. } => !PARTS.iter().any(|part| name.contains(part)),
        _ => true,
    });
    declarations
}

/// Returns whether the program can reach `ReflectionGenerator` or `ReflectionFiber`.
///
/// Reading another stack's frames makes every function keep a snapshot of its arguments, so
/// other programs do not get the two classes at all.
fn reflects_coroutines(program: &[Stmt], usage: &crate::prelude_prune::usage::Usage) -> bool {
    ["reflectiongenerator", "reflectionfiber"]
        .iter()
        .any(|name| usage.classes.contains(*name) || usage.literals.iter().any(|literal| literal.eq_ignore_ascii_case(name)))
        || reflected_class_names(program, usage).is_none()
}

/// Returns whether the program itself declares the global class `name`.
fn declares_class(program: &[Stmt], name: &str) -> bool {
    program.iter().any(|stmt| match &stmt.kind {
        StmtKind::ClassDecl { name: declared, .. } => declared.eq_ignore_ascii_case(name),
        StmtKind::NamespaceBlock { name: None, body } => declares_class(body, name),
        StmtKind::IncludeOnceGuard { body, .. } | StmtKind::Synthetic(body) => declares_class(body, name),
        _ => false,
    })
}

/// Collects top-level constants, qualifying each with the namespace in force.
fn collect_constants(program: &[Stmt], namespace: &str, out: &mut Vec<UserConstant>) {
    let mut namespace = namespace.to_string();
    for stmt in program {
        match &stmt.kind {
            StmtKind::NamespaceDecl { name } => {
                namespace = name.as_ref().map(|name| name.as_canonical()).unwrap_or_default();
            }
            StmtKind::NamespaceBlock { name, body } => {
                let inner = name.as_ref().map(|name| name.as_canonical()).unwrap_or_default();
                collect_constants(body, &inner, out);
            }
            StmtKind::IncludeOnceGuard { body, .. } | StmtKind::Synthetic(body) => {
                collect_constants(body, &namespace, out);
            }
            StmtKind::ConstDecl { name, .. } => out.push(UserConstant {
                name: if namespace.is_empty() { name.clone() } else { format!("{namespace}\\{name}") },
                file: crate::source::canonical_span_source_path(stmt.span),
                attributes: stmt.attributes.clone(),
            }),
            StmtKind::ExprStmt(expr) => {
                if let ExprKind::FunctionCall { name, args } = &expr.kind {
                    if name.as_str().trim_start_matches('\\').eq_ignore_ascii_case("define") {
                        if let Some(ExprKind::StringLiteral(constant)) = args.first().map(|arg| &arg.kind) {
                            out.push(UserConstant {
                                name: constant.trim_start_matches('\\').to_string(),
                                file: crate::source::canonical_span_source_path(stmt.span),
                                attributes: Vec::new(),
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashMap};

    /// Every private slot of a reflector, inherited or its own, is hidden from dumps and casts.
    #[test]
    fn the_catalog_hides_every_private_slot() {
        let program = declarations();
        let mut classes = HashMap::new();
        for stmt in &program {
            if let StmtKind::ClassDecl { name, extends, properties, .. } = &stmt.kind {
                let slots: Vec<&str> =
                    properties.iter().map(|property| property.name.as_str()).filter(|name| name.starts_with("__")).collect();
                classes.insert(name.as_str(), (extends.as_ref().map(|parent| parent.as_str()), slots));
            }
        }
        assert!(classes.len() > 20, "the prelude declares the whole family");
        for name in classes.keys() {
            let mut slots = BTreeSet::new();
            let mut current = Some(*name);
            while let Some((parent, own)) = current.and_then(|name| classes.get(name.trim_start_matches('\\'))) {
                slots.extend(own.iter().copied());
                current = *parent;
            }
            let hidden: BTreeSet<&str> = elephc_builtin_contract::lookup_class(name)
                .map(|contract| contract.hidden_properties.iter().copied().collect())
                .unwrap_or_default();
            assert_eq!(hidden, slots, "{name}");
        }
    }
}
