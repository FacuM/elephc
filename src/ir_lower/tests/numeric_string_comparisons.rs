//! Purpose:
//! Pins boxed string equality and length-aware numeric classification across supported targets.
//!
//! Called from:
//! - The AST-to-EIR unit test module.
//!
//! Key details:
//! - Mixed tags must select PHP equality rules rather than unconditional integer coercion.
//! - Typed and boxed strings share the numeric helper that checks the complete PHP byte length.

/// Returns the assembly emitted for one user function, between its `@fn` and `@endfn` markers.
///
/// The module also carries synthesized prelude classes whose bodies may legitimately call
/// the helpers these assertions exclude, so each check is scoped to the function it is about.
fn function_body<'a>(assembly: &'a str, name: &str, target: &str) -> &'a str {
    assembly
        .split(&format!("@fn name={name} "))
        .nth(1)
        .unwrap_or_else(|| panic!("{target}: missing {name} assembly"))
        .split(&format!("@endfn name={name}"))
        .next()
        .unwrap()
}

/// Every backend dispatches boxed equality and both numeric string paths to the shared helpers.
#[test]
fn review_numeric_string_helpers_are_selected_on_all_targets() {
    use crate::codegen::platform::Target;
    use std::path::Path;

    let source = r#"<?php
function reviewLoosePair(mixed $a, mixed $b): bool { return $a == $b; }
function reviewTypedNumeric(string $a): bool { return is_numeric($a); }
function reviewBoxedNumeric(mixed $a): bool { return is_numeric($a); }
echo reviewLoosePair("1e309", "1e310");
echo reviewTypedNumeric("2\0"), reviewBoxedNumeric("2\0");
"#;
    for name in ["macos-aarch64", "ios-arm64", "ios-sim-arm64", "linux-aarch64", "linux-x86_64"] {
        let module = super::lower_source_at_for_target(
            source, Path::new("main.php"), Path::new("."), Target::parse(name).unwrap(),
        );
        let assembly = crate::codegen::generate_user_asm_from_ir(&module, false, false)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let loose = function_body(&assembly, "reviewLoosePair", name);
        assert!(loose.contains("__rt_mixed_loose_eq"), "{name}: {loose}");
        assert!(!loose.contains("__rt_mixed_cast_int"), "{name}: {loose}");
        for function in ["reviewTypedNumeric", "reviewBoxedNumeric"] {
            let body = function_body(&assembly, function, name);
            assert!(body.contains("__rt_str_numeric_ex"), "{name}: {body}");
            assert!(!body.contains("__rt_str_to_number"), "{name}: {body}");
        }
    }
}

/// Every backend compares a number with a string through the shared exact helper.
#[test]
fn number_string_equality_uses_the_exact_helper_on_all_targets() {
    use crate::codegen::platform::Target;
    use std::path::Path;

    let source = r#"<?php
function typedPair(int $a, string $b): bool { return $a == $b; }
function boxedPair(int $a, mixed $b): bool { return $a != $b; }
function floatPair(float $a, string $b): bool { return $b == $a; }
function needleInt(int $a, string $b): bool { return in_array($a, [$b, "x"]); }
echo typedPair(1, "1"), boxedPair(1, "1"), floatPair(1.0, "1"), needleInt(1, "1");
"#;
    for name in ["macos-aarch64", "ios-arm64", "ios-sim-arm64", "linux-aarch64", "linux-x86_64"] {
        let module = super::lower_source_at_for_target(
            source, Path::new("main.php"), Path::new("."), Target::parse(name).unwrap(),
        );
        let assembly = crate::codegen::generate_user_asm_from_ir(&module, false, false)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        for function in ["typedPair", "boxedPair", "floatPair", "needleInt"] {
            let body = function_body(&assembly, function, name);
            assert!(body.contains("__rt_num_str_loose_eq"), "{name} {function}: {body}");
            assert!(!body.contains("__rt_str_to_number"), "{name} {function}: {body}");
        }
    }
}
