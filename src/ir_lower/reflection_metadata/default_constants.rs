//! Purpose:
//! Names the constants php-src's arginfo spells as defaults of internal parameters, where the
//! compiler's own signature only keeps the value.
//!
//! Called from:
//! - `internals` for builtin functions and `callables` for methods of internal classes.
//!
//! Key details:
//! - Listed from PHP 8.5.10 (`ReflectionParameter::getDefaultValueConstantName()`), sorted by
//!   callable, then parameter.
//! - A constant this compiler does not define leaves the signature's own default in place.

use crate::names::{Name, NameKind};
use crate::parser::ast::{Expr, ExprKind, StaticReceiver};
use crate::span::Span;

/// `(callable, parameter, constant)` for every internal default that names a constant.
const DEFAULT_CONSTANTS: &[(&str, &str, &str)] = &[
    ("ArrayIterator::asort", "flags", "SORT_REGULAR"),
    ("ArrayIterator::ksort", "flags", "SORT_REGULAR"),
    ("ArrayObject::asort", "flags", "SORT_REGULAR"),
    ("ArrayObject::ksort", "flags", "SORT_REGULAR"),
    ("Attribute::__construct", "flags", "Attribute::TARGET_ALL"),
    ("CachingIterator::__construct", "flags", "CachingIterator::CALL_TOSTRING"),
    ("DateTimeZone::getTransitions", "timestampBegin", "PHP_INT_MIN"),
    ("DateTimeZone::listIdentifiers", "timezoneGroup", "DateTimeZone::ALL"),
    ("ErrorException::__construct", "severity", "E_ERROR"),
    ("Random\\Engine\\Mt19937::__construct", "mode", "MT_RAND_MT19937"),
    ("Random\\Randomizer::getFloat", "boundary", "Random\\IntervalBoundary::ClosedOpen"),
    ("RecursiveCachingIterator::__construct", "flags", "RecursiveCachingIterator::CALL_TOSTRING"),
    ("RecursiveIteratorIterator::__construct", "mode", "RecursiveIteratorIterator::LEAVES_ONLY"),
    ("RecursiveRegexIterator::__construct", "mode", "RecursiveRegexIterator::MATCH"),
    ("RecursiveTreeIterator::__construct", "cachingIteratorFlags", "CachingIterator::CATCH_GET_CHILD"),
    ("RecursiveTreeIterator::__construct", "flags", "RecursiveTreeIterator::BYPASS_KEY"),
    ("RecursiveTreeIterator::__construct", "mode", "RecursiveTreeIterator::SELF_FIRST"),
    ("ReflectionFiber::getTrace", "options", "DEBUG_BACKTRACE_PROVIDE_OBJECT"),
    ("ReflectionGenerator::getTrace", "options", "DEBUG_BACKTRACE_PROVIDE_OBJECT"),
    ("RegexIterator::__construct", "mode", "RegexIterator::MATCH"),
    ("SplFileObject::fseek", "whence", "SEEK_SET"),
    ("SplObjectStorage::count", "mode", "COUNT_NORMAL"),
    ("Uri\\Rfc3986\\Uri::equals", "comparisonMode", "Uri\\UriComparisonMode::ExcludeFragment"),
    ("Uri\\WhatWg\\Url::equals", "comparisonMode", "Uri\\UriComparisonMode::ExcludeFragment"),
    ("array_change_key_case", "case", "CASE_LOWER"),
    ("array_unique", "flags", "SORT_STRING"),
    ("arsort", "flags", "SORT_REGULAR"),
    ("asort", "flags", "SORT_REGULAR"),
    ("count", "mode", "COUNT_NORMAL"),
    ("date_sunrise", "returnFormat", "SUNFUNCS_RET_STRING"),
    ("date_sunset", "returnFormat", "SUNFUNCS_RET_STRING"),
    ("debug_backtrace", "options", "DEBUG_BACKTRACE_PROVIDE_OBJECT"),
    ("dns_get_record", "type", "DNS_ANY"),
    ("explode", "limit", "PHP_INT_MAX"),
    ("extract", "flags", "EXTR_OVERWRITE"),
    ("fseek", "whence", "SEEK_SET"),
    ("get_html_translation_table", "table", "HTML_SPECIALCHARS"),
    ("http_build_query", "encoding_type", "PHP_QUERY_RFC1738"),
    ("krsort", "flags", "SORT_REGULAR"),
    ("ksort", "flags", "SORT_REGULAR"),
    ("log", "base", "M_E"),
    ("mt_srand", "mode", "MT_RAND_MT19937"),
    ("ob_start", "flags", "PHP_OUTPUT_HANDLER_STDFLAGS"),
    ("parse_ini_file", "scanner_mode", "INI_SCANNER_NORMAL"),
    ("parse_ini_string", "scanner_mode", "INI_SCANNER_NORMAL"),
    ("pathinfo", "flags", "PATHINFO_ALL"),
    ("phpcredits", "flags", "CREDITS_ALL"),
    ("phpinfo", "flags", "INFO_ALL"),
    ("round", "mode", "RoundingMode::HalfAwayFromZero"),
    ("rsort", "flags", "SORT_REGULAR"),
    ("scandir", "sorting_order", "SCANDIR_SORT_ASCENDING"),
    ("set_error_handler", "error_levels", "E_ALL"),
    ("sizeof", "mode", "COUNT_NORMAL"),
    ("sort", "flags", "SORT_REGULAR"),
    ("srand", "mode", "MT_RAND_MT19937"),
    ("str_pad", "pad_type", "STR_PAD_RIGHT"),
    ("stream_socket_client", "flags", "STREAM_CLIENT_CONNECT"),
    ("timezone_identifiers_list", "timezoneGroup", "DateTimeZone::ALL"),
    ("timezone_transitions_get", "timestampBegin", "PHP_INT_MIN"),
    ("trigger_error", "error_level", "E_USER_NOTICE"),
    ("user_error", "error_level", "E_USER_NOTICE"),
];

/// Returns the constant an internal callable's parameter defaults to, and the expression reading it.
pub(super) fn default_constant(callable: &str, parameter: &str) -> Option<(Expr, &'static str)> {
    let (_, _, constant) = DEFAULT_CONSTANTS
        .iter()
        .find(|(name, param, _)| name.eq_ignore_ascii_case(callable) && *param == parameter)?;
    let kind = match constant.split_once("::") {
        Some((class, name)) => ExprKind::ScopedConstantAccess {
            receiver: StaticReceiver::Named(Name::from_parts(
                NameKind::FullyQualified,
                class.split('\\').map(str::to_string).collect(),
            )),
            name: name.to_string(),
        },
        None if elephc_builtin_contract::lookup_constant(constant).is_none() => return None,
        None => ExprKind::ConstRef(Name::unqualified(*constant)),
    };
    Some((Expr::new(kind, Span::dummy()), constant))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies that names match without case and that a parameter without a constant has none.
    #[test]
    fn default_constants_are_found_by_callable_and_parameter() {
        let (expr, name) = default_constant("DateTimeZone::listidentifiers", "timezoneGroup").unwrap();
        assert_eq!(name, "DateTimeZone::ALL");
        assert!(matches!(expr.kind, ExprKind::ScopedConstantAccess { .. }));
        assert!(matches!(default_constant("sort", "flags"), Some((_, "SORT_REGULAR"))));
        assert!(default_constant("sort", "array").is_none());
    }
}
