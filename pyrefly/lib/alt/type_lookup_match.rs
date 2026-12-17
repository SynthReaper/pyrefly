/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

//! Lower a declarative match table to callable arms in the defining module.

use pyrefly_config::error_kind::ErrorKind;
use pyrefly_python::ast::Ast;
use pyrefly_types::callable::Callable;
use pyrefly_types::callable::Param;
use pyrefly_types::callable::ParamList;
use pyrefly_types::callable::Params;
use pyrefly_types::callable::Required;
use pyrefly_types::literal::LitStyle;
use pyrefly_types::special_form::SpecialForm;
use pyrefly_types::tuple::Tuple;
use pyrefly_types::types::Type;
use ruff_python_ast::Expr;
use ruff_python_ast::Operator;
use ruff_python_ast::Pattern;
use ruff_python_ast::UnaryOp;
use ruff_text_size::Ranged;
use ruff_text_size::TextRange;
use vec1::Vec1;

use crate::alt::answers::LookupAnswer;
use crate::alt::answers_solver::AnswersSolver;
use crate::alt::solve::TypeFormContext;
use crate::alt::type_lookup::lookup_signature_arity;
use crate::binding::type_match::TypeMatchBody;
use crate::error::collector::ErrorCollector;

fn dotted_name(expr: &Expr) -> bool {
    match expr {
        Expr::Name(_) => true,
        Expr::Attribute(attr) => dotted_name(&attr.value),
        _ => false,
    }
}

// Quoted type expressions are not supported in case results: the saved syntax
// precedes the binder's forward-reference rewriting. Literal patterns are separate.
fn type_expression(expr: &Expr, in_subscript: bool) -> bool {
    match expr {
        Expr::Name(_) | Expr::NoneLiteral(_) => true,
        Expr::Attribute(_) => dotted_name(expr),
        Expr::Subscript(subscript) => {
            dotted_name(&subscript.value) && type_expression(&subscript.slice, true)
        }
        Expr::BinOp(op) if op.op == Operator::BitOr => {
            type_expression(&op.left, in_subscript) && type_expression(&op.right, in_subscript)
        }
        Expr::Tuple(tuple) if in_subscript => tuple.elts.iter().all(|e| type_expression(e, true)),
        Expr::BytesLiteral(_)
        | Expr::BooleanLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::EllipsisLiteral(_) => in_subscript,
        Expr::UnaryOp(op) if in_subscript && matches!(op.op, UnaryOp::UAdd | UnaryOp::USub) => {
            matches!(&*op.operand, Expr::NumberLiteral(_))
        }
        _ => false,
    }
}

fn closed(ty: &Type) -> bool {
    !ty.any(|ty| {
        ty.is_error()
            || matches!(
                ty,
                Type::Quantified(_)
                    | Type::Var(_)
                    | Type::TypeVar(_)
                    | Type::TypeVarTuple(_)
                    | Type::ParamSpec(_)
                    | Type::SelfType(_)
                    | Type::TypeLookupApplication(_)
            )
    })
}

impl<'ctx, 'answer, Ans: LookupAnswer> AnswersSolver<'ctx, 'answer, Ans> {
    pub(crate) fn lower_type_match(
        &self,
        body: &TypeMatchBody,
        signature: &Callable,
        errors: &ErrorCollector,
    ) -> Option<Vec1<Callable>> {
        lookup_signature_arity(signature)
            .inspect_err(|reason| {
                self.bad_match(body.cases[0].pattern.range(), &reason.to_string(), errors)
            })
            .ok()?;
        let Params::List(params) = &signature.params else {
            return None;
        };
        let input = params.items().get(1)?.as_type();
        let mut arms = Vec::new();
        for case in &body.cases {
            let Expr::Call(call) = &case.result else {
                self.bad_match(
                    case.result.range(),
                    "return `TypeForm(...)` in each case",
                    errors,
                );
                return None;
            };
            let [expr] = call.arguments.args.as_ref() else {
                self.bad_match(
                    case.result.range(),
                    "return `TypeForm(...)` in each case",
                    errors,
                );
                return None;
            };
            if !call.arguments.keywords.is_empty()
                || !dotted_name(&call.func)
                || !matches!(self.expr_infer(&call.func, errors), Type::Type(inner)
                    if matches!(*inner, Type::SpecialForm(SpecialForm::TypeForm)))
            {
                self.bad_match(
                    case.result.range(),
                    "return `TypeForm(...)` in each case",
                    errors,
                );
                return None;
            }
            if !type_expression(expr, false) {
                self.bad_match(
                    expr.range(),
                    "use a type expression without calls, assignments, or quoted types",
                    errors,
                );
                return None;
            }
            let result = self.expr_untype(expr, TypeFormContext::TypeLookupDefinition, errors);
            let result = self.heap.mk_typeform(result);
            if !closed(&result) || !self.is_subset_eq(&result, &signature.ret) {
                self.bad_match(
                    case.result.range(),
                    "return a closed type form within the declared result",
                    errors,
                );
                return None;
            }
            let alternatives = match &case.pattern {
                Pattern::MatchOr(or) => or.patterns.as_slice(),
                pattern => std::slice::from_ref(pattern),
            };
            for pattern in alternatives {
                let arg = if pattern.is_wildcard() {
                    input.clone()
                } else if let Type::TypeForm(domain) = input {
                    self.heap
                        .mk_typeform(self.match_type_pattern(pattern, Some(domain), errors)?)
                } else if let Type::Tuple(Tuple::Concrete(domains)) = input
                    && let [Type::TypeForm(left_domain), Type::TypeForm(right_domain)] =
                        domains.as_slice()
                    && let Pattern::MatchSequence(seq) = pattern
                    && let [left, right] = seq.patterns.as_slice()
                {
                    self.heap.mk_concrete_tuple(vec![
                        self.heap.mk_typeform(self.match_type_pattern(
                            left,
                            Some(left_domain),
                            errors,
                        )?),
                        self.heap.mk_typeform(self.match_type_pattern(
                            right,
                            Some(right_domain),
                            errors,
                        )?),
                    ])
                } else {
                    self.bad_match(
                        pattern.range(),
                        "use a pair pattern for two lookup operands",
                        errors,
                    );
                    return None;
                };
                if !closed(&arg) || !self.is_subset_eq(&arg, input) {
                    self.bad_match(
                        pattern.range(),
                        "use a closed pattern within the declared input",
                        errors,
                    );
                    return None;
                }
                arms.push(Callable::list(
                    ParamList::new(vec![Param::PosOnly(None, arg, Required::Required)]),
                    result.clone(),
                ));
            }
        }
        if let Some(exc) = &body.no_match {
            let c = match exc {
                Expr::Call(call)
                    if call.arguments.keywords.is_empty()
                        && matches!(
                            call.arguments.args.as_ref(),
                            [] | [Expr::StringLiteral(_)]
                        ) =>
                {
                    &*call.func
                }
                _ => exc,
            };
            if !dotted_name(c)
                || !matches!(self.expr_infer(c, errors), Type::ClassDef(cls)
                if cls.module_name().as_str() == "builtins" && cls.name(self).as_str() == "TypeError")
            {
                self.bad_match(
                    exc.range(),
                    "the no-match case must raise `TypeError`",
                    errors,
                );
                return None;
            }
        }
        Some(Vec1::try_from_vec(arms).expect("a valid match table has at least one arm"))
    }

    fn match_type_pattern(
        &self,
        pattern: &Pattern,
        domain: Option<&Type>,
        errors: &ErrorCollector,
    ) -> Option<Type> {
        let ty = match pattern {
            _ if pattern.is_wildcard() => domain
                .cloned()
                .unwrap_or_else(|| self.heap.mk_class_type(self.stdlib.object().clone())),
            Pattern::MatchValue(p)
                if matches!(&*p.value, Expr::Attribute(_)) && dotted_name(&p.value) =>
            {
                let value = self.expr_infer(&p.value, errors);
                match value {
                    Type::Literal(_) => value.with_literal_style(LitStyle::Explicit),
                    _ => self.expr_untype(&p.value, TypeFormContext::TypeLookupDefinition, errors),
                }
            }
            Pattern::MatchValue(p)
                if matches!(
                    &*p.value,
                    Expr::StringLiteral(_)
                        | Expr::BytesLiteral(_)
                        | Expr::NumberLiteral(_)
                        | Expr::UnaryOp(_)
                ) =>
            {
                let value = self.expr_infer(&p.value, errors);
                if !matches!(value, Type::Literal(_)) {
                    self.bad_match(pattern.range(), "use a supported literal pattern", errors);
                    return None;
                }
                value.with_literal_style(LitStyle::Explicit)
            }
            Pattern::MatchSingleton(p) => self
                .expr_infer(&Ast::pattern_match_singleton_to_expr(p), errors)
                .with_literal_style(LitStyle::Explicit),
            Pattern::MatchOr(p) => self.unions(
                p.patterns
                    .iter()
                    .map(|p| self.match_type_pattern(p, domain, errors))
                    .collect::<Option<Vec<_>>>()?,
            ),
            Pattern::MatchSequence(p) => {
                self.heap.mk_concrete_tuple(
                    p.patterns
                        .iter()
                        .enumerate()
                        .map(|(i, pattern)| {
                            // A wildcard inherits the declared slot, not the
                            // checker-wide `object` top type.
                            let item_domain = match domain {
                                Some(Type::Tuple(Tuple::Concrete(items))) => items.get(i),
                                Some(Type::Tuple(Tuple::Unbounded(item))) => Some(item.as_ref()),
                                _ => None,
                            };
                            self.match_type_pattern(pattern, item_domain, errors)
                        })
                        .collect::<Option<Vec<_>>>()?,
                )
            }
            _ => {
                self.bad_match(
                    pattern.range(),
                    "use dotted type forms, literals, fixed tuples, `|`, or `_` (no captures)",
                    errors,
                );
                return None;
            }
        };
        Some(ty)
    }

    fn bad_match(&self, range: TextRange, message: &str, errors: &ErrorCollector) {
        self.error(
            errors,
            range,
            ErrorKind::BadFunctionDefinition,
            format!("Invalid @type_match: {message}"),
        );
    }
}
