//! Purpose:
//! Rust AST builders for the functions that print exception stack traces.
//!
//! Called from:
//! - `crate::throwable_prelude::inject_if_used()`.
//!
//! Key details:
//! - Generated from PHP source with `synthetic_class::transcribe`; no PHP text is parsed here.

use crate::parser::ast::*;
use crate::synthetic_class::*;

/// `__elephc_throwable_argument` — transcribed from the PHP form.
fn decl_fn_elephc_throwable_argument() -> Stmt {
    function("__elephc_throwable_argument")
        .param("value", t_mixed())
        .returns(TypeExpr::Str)
        .body(vec![
            s_if(
                e_binop(e_var("value"), BinOp::StrictEq, e_null()),
                vec![
                    s_return(e_str("NULL")),
                ],
                vec![],
                None,
            ),
            s_if(
                e_call("is_bool", vec![e_var("value")]),
                vec![
                    s_return(e_ternary(e_var("value"), e_str("true"), e_str("false"))),
                ],
                vec![],
                None,
            ),
            s_if(
                e_call("is_int", vec![e_var("value")]),
                vec![
                    s_return(e_cast(CastType::String, e_var("value"))),
                ],
                vec![],
                None,
            ),
            s_if(
                e_call("is_float", vec![e_var("value")]),
                vec![
                    s_if(
                        e_call("is_nan", vec![e_var("value")]),
                        vec![
                            s_return(e_str("NAN")),
                        ],
                        vec![],
                        None,
                    ),
                    s_assign("text", e_cast(CastType::String, e_var("value"))),
                    s_return(e_ternary(e_binop(e_call("is_finite", vec![e_var("value")]), BinOp::And, e_not(e_call("str_contains", vec![e_var("text"), e_str(".")]))), e_binop(e_var("text"), BinOp::Concat, e_str(".0")), e_var("text"))),
                ],
                vec![],
                None,
            ),
            s_if(
                e_call("is_string", vec![e_var("value")]),
                vec![
                    s_assign("text", e_str("'")),
                    s_assign("length", e_call("strlen", vec![e_var("value")])),
                    s_for(Some(s_assign("i", e_int(0))), Some(e_binop(e_binop(e_var("i"), BinOp::Lt, e_var("length")), BinOp::And, e_binop(e_var("i"), BinOp::Lt, e_int(15)))), Some(s_expr(e_post_inc("i"))), vec![
                        s_assign("code", e_call("ord", vec![e_index(e_var("value"), e_var("i"))])),
                        s_if(
                            e_binop(e_var("code"), BinOp::StrictEq, e_int(92)),
                            vec![
                                s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_str("\\\\"))),
                            ],
                            vec![
                            (e_binop(e_binop(e_var("code"), BinOp::GtEq, e_int(32)), BinOp::And, e_binop(e_var("code"), BinOp::Lt, e_int(127))), vec![
                                s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_call("chr", vec![e_var("code")]))),
                            ]),
                            (e_binop(e_binop(e_var("code"), BinOp::GtEq, e_int(9)), BinOp::And, e_binop(e_var("code"), BinOp::LtEq, e_int(13))), vec![
                                s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_binop(e_str("\\"), BinOp::Concat, e_call("substr", vec![e_str("tnvfr"), e_binop(e_var("code"), BinOp::Sub, e_int(9)), e_int(1)])))),
                            ]),
                            (e_binop(e_var("code"), BinOp::StrictEq, e_int(27)), vec![
                                s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_str("\\e"))),
                            ]),
                        ],
                            Some(vec![
                            s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_binop(e_binop(e_str("\\x"), BinOp::Concat, e_ternary(e_binop(e_var("code"), BinOp::Lt, e_int(16)), e_str("0"), e_str(""))), BinOp::Concat, e_call("strtoupper", vec![e_call("dechex", vec![e_var("code")])])))),
                        ]),
                        ),
                    ]),
                    s_return(e_binop(e_var("text"), BinOp::Concat, e_ternary(e_binop(e_var("length"), BinOp::Gt, e_int(15)), e_str("...'"), e_str("'")))),
                ],
                vec![],
                None,
            ),
            s_if(
                e_call("is_array", vec![e_var("value")]),
                vec![
                    s_return(e_str("Array")),
                ],
                vec![],
                None,
            ),
            s_if(
                e_instance_of(e_var("value"), "UnitEnum"),
                vec![
                    s_return(e_binop(e_binop(e_call("get_class", vec![e_var("value")]), BinOp::Concat, e_str("::")), BinOp::Concat, e_prop(e_var("value"), "name"))),
                ],
                vec![],
                None,
            ),
            s_if(
                e_call("is_object", vec![e_var("value")]),
                vec![
                    s_assign("class", e_call("get_class", vec![e_var("value")])),
                    s_assign("end", e_call("strpos", vec![e_var("class"), e_str("\0")])),
                    s_return(e_binop(e_binop(e_str("Object("), BinOp::Concat, e_ternary(e_binop(e_var("end"), BinOp::StrictEq, e_bool(false)), e_var("class"), e_call("substr", vec![e_var("class"), e_int(0), e_var("end")]))), BinOp::Concat, e_str(")"))),
                ],
                vec![],
                None,
            ),
            s_return(e_binop(e_str("Resource id #"), BinOp::Concat, e_call("get_resource_id", vec![e_var("value")]))),
        ])
        .build()
}

/// `__elephc_throwable_trace_text` — transcribed from the PHP form.
fn decl_fn_elephc_throwable_trace_text() -> Stmt {
    function("__elephc_throwable_trace_text")
        .param("trace", t_array())
        .returns(TypeExpr::Str)
        .body(vec![
            s_assign("text", e_str("")),
            s_assign("number", e_int(0)),
            s_foreach(e_var("trace"), None, "frame", vec![
                s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_binop(e_binop(e_str("#"), BinOp::Concat, e_var("number")), BinOp::Concat, e_str(" ")))),
                s_if(
                    e_call("isset", vec![e_index(e_var("frame"), e_str("file"))]),
                    vec![
                        s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_binop(e_binop(e_binop(e_index(e_var("frame"), e_str("file")), BinOp::Concat, e_str("(")), BinOp::Concat, e_index(e_var("frame"), e_str("line"))), BinOp::Concat, e_str("): ")))),
                    ],
                    vec![],
                    Some(vec![
                    s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_str("[internal function]: "))),
                ]),
                ),
                s_if(
                    e_call("isset", vec![e_index(e_var("frame"), e_str("class"))]),
                    vec![
                        s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_binop(e_index(e_var("frame"), e_str("class")), BinOp::Concat, e_index(e_var("frame"), e_str("type"))))),
                    ],
                    vec![],
                    None,
                ),
                s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_binop(e_index(e_var("frame"), e_str("function")), BinOp::Concat, e_str("(")))),
                s_assign("separator", e_str("")),
                s_foreach(e_null_coalesce(e_index(e_var("frame"), e_str("args")), e_array(vec![])), Some("name"), "argument", vec![
                    s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_var("separator"))),
                    s_if(
                        e_call("is_string", vec![e_var("name")]),
                        vec![
                            s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_binop(e_var("name"), BinOp::Concat, e_str(": ")))),
                        ],
                        vec![],
                        None,
                    ),
                    s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_call("__elephc_throwable_argument", vec![e_var("argument")]))),
                    s_assign("separator", e_str(", ")),
                ]),
                s_assign("text", e_binop(e_var("text"), BinOp::Concat, e_str(")\n"))),
                s_expr(e_post_inc("number")),
            ]),
            s_return(e_binop(e_binop(e_binop(e_var("text"), BinOp::Concat, e_str("#")), BinOp::Concat, e_var("number")), BinOp::Concat, e_str(" {main}"))),
        ])
        .build()
}

/// `__elephc_throwable_trace` — transcribed from the PHP form.
fn decl_fn_elephc_throwable_trace() -> Stmt {
    function("__elephc_throwable_trace")
        .param("exception", t_class("Throwable"))
        .returns(TypeExpr::Str)
        .body(vec![
            s_return(e_call("__elephc_throwable_trace_text", vec![e_method_call(e_var("exception"), "getTrace", vec![])])),
        ])
        .build()
}

/// `__elephc_throwable_text` — transcribed from the PHP form.
fn decl_fn_elephc_throwable_text() -> Stmt {
    function("__elephc_throwable_text")
        .param("exception", t_class("Throwable"))
        .returns(TypeExpr::Str)
        .body(vec![
            s_assign("text", e_str("")),
            s_assign("current", e_var("exception")),
            s_while(e_binop(e_var("current"), BinOp::StrictNotEq, e_null()), vec![
                s_assign("message", e_method_call(e_var("current"), "getMessage", vec![])),
                s_assign("class", e_call("get_class", vec![e_var("current")])),
                s_if(
                    e_binop(e_binop(e_binop(e_var("class"), BinOp::StrictEq, e_str("TypeError")), BinOp::Or, e_binop(e_var("class"), BinOp::StrictEq, e_str("ArgumentCountError"))), BinOp::And, e_call("str_contains", vec![e_var("message"), e_str(", called in ")])),
                    vec![
                        s_assign("message", e_binop(e_var("message"), BinOp::Concat, e_str(" and defined"))),
                    ],
                    vec![],
                    None,
                ),
                s_assign("text", e_binop(e_binop(e_binop(e_binop(e_binop(e_binop(e_binop(e_binop(e_var("class"), BinOp::Concat, e_ternary(e_binop(e_var("message"), BinOp::StrictEq, e_str("")), e_str(""), e_binop(e_str(": "), BinOp::Concat, e_var("message")))), BinOp::Concat, e_str(" in ")), BinOp::Concat, e_method_call(e_var("current"), "getFile", vec![])), BinOp::Concat, e_str(":")), BinOp::Concat, e_method_call(e_var("current"), "getLine", vec![])), BinOp::Concat, e_str("\nStack trace:\n")), BinOp::Concat, e_call("__elephc_throwable_trace", vec![e_var("current")])), BinOp::Concat, e_ternary(e_binop(e_var("text"), BinOp::StrictEq, e_str("")), e_str(""), e_binop(e_str("\n\nNext "), BinOp::Concat, e_var("text"))))),
                s_assign("current", e_method_call(e_var("current"), "getPrevious", vec![])),
            ]),
            s_return(e_var("text")),
        ])
        .build()
}

/// Builds the whole surface, one declaration per helper above.
pub(crate) fn declarations() -> Program {
    internal_declarations(|| {
        vec![
            decl_fn_elephc_throwable_argument(),
            decl_fn_elephc_throwable_trace_text(),
            decl_fn_elephc_throwable_trace(),
            decl_fn_elephc_throwable_text(),
        ]
    })
}
