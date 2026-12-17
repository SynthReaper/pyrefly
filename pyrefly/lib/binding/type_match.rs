/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

//! Syntax of declarative `@type_match` methods, separate from runtime match analysis.

use pyrefly_python::dunder;
use ruff_python_ast::Expr;
use ruff_python_ast::Pattern;
use ruff_python_ast::Stmt;
use ruff_python_ast::StmtFunctionDef;
use ruff_text_size::TextRange;

#[derive(Clone, Debug)]
pub(crate) struct TypeMatchCase {
    pub(crate) pattern: Pattern,
    pub(crate) result: Expr,
}

#[derive(Clone, Debug)]
pub(crate) struct TypeMatchBody {
    pub(crate) range: TextRange,
    pub(crate) cases: Box<[TypeMatchCase]>,
    pub(crate) no_match: Option<Expr>,
}

impl TypeMatchBody {
    pub(crate) fn parse(def: &StmtFunctionDef) -> Option<Self> {
        if def.name.id != dunder::CLASS_GETITEM
            || def.decorator_list.len() != 1
            || def.is_async
            || def.type_params.is_some()
        {
            return None;
        }
        let mut params = def.parameters.iter_non_variadic_params();
        params.next()?;
        let input = params.next()?;
        if params.next().is_some() {
            return None;
        }
        let [Stmt::Match(stmt)] = def.body.as_slice() else {
            return None;
        };
        if !matches!(stmt.subject.as_ref(), Expr::Name(name) if name.id == input.parameter.name.id)
        {
            return None;
        }
        let mut cases = Vec::new();
        let mut no_match = None;
        for (i, case) in stmt.cases.iter().enumerate() {
            if case.guard.is_some() {
                return None;
            }
            match case.body.as_slice() {
                [Stmt::Return(ret)] => cases.push(TypeMatchCase {
                    pattern: case.pattern.clone(),
                    result: ret.value.as_deref()?.clone(),
                }),
                [Stmt::Raise(raise)]
                    if i + 1 == stmt.cases.len()
                        && case.pattern.is_wildcard()
                        && raise.cause.is_none() =>
                {
                    no_match = Some(raise.exc.as_deref()?.clone());
                }
                _ => return None,
            }
        }
        (!cases.is_empty()).then(|| Self {
            range: stmt.range,
            cases: cases.into_boxed_slice(),
            no_match,
        })
    }
}
