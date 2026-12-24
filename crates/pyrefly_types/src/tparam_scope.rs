/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

//! The type parameters that are in scope at a place in a type, and how to put something there
//! without changing which type parameters it means.
//!
//! In `[V](v: V, s: T) -> V`, `T` can stand for a `V` that is not the one in the list, for example
//! when the function of this type is called in its own body. Replacing `T` with that `V` as it is
//! would give `[V](v: V, s: V) -> V`, where the list captures it. So the list has to declare a copy
//! of its `V` instead: `[V'](v: V', s: V) -> V'`.

use std::cell::Cell;
use std::sync::Arc;

use pyrefly_util::visit::Visit;
use pyrefly_util::visit::VisitMut;
use starlark_map::small_map::SmallMap;
use starlark_map::small_set::SmallSet;

use crate::quantified::Quantified;
use crate::types::TParams;
use crate::types::Type;

/// The lists of type parameters around a place in a type.
pub struct TParamScope<'a> {
    /// The innermost list, or an empty one if there is none.
    tparams: &'a TParams,
    outer: Option<&'a TParamScope<'a>>,
    /// Whether a list declares a type parameter that a replacement mentions, so that the
    /// replacement contains type parameters that are marked with `Quantified::as_captured`.
    has_captured: Cell<bool>,
}

impl TParamScope<'static> {
    /// The scope of a place that no list is around.
    pub fn empty() -> Self {
        Self {
            tparams: TParams::empty_ref(),
            outer: None,
            has_captured: Cell::new(false),
        }
    }
}

impl TParamScope<'_> {
    pub fn declares(&self, q: &Quantified) -> bool {
        self.tparams.iter().any(|x| x == q) || self.outer.is_some_and(|outer| outer.declares(q))
    }

    /// Prepares `replacement` for this place. Type parameters that it mentions are not those that
    /// the lists around the place declare.
    pub fn place(&self, replacement: &mut Type) {
        if self.outer.is_none() {
            return;
        }
        let mut captured = SmallMap::new();
        replacement.for_each_free_quantified(&mut |q| {
            if self.declares(q) {
                captured.insert(q.clone(), q.as_captured());
            }
        });
        if !captured.is_empty() {
            rename(replacement, &captured);
            self.has_captured.set(true);
        }
    }

    /// Visits the types in the `body` that `tparams` scopes over, and then renames the type
    /// parameters that would capture something that `f` has placed in it.
    pub(crate) fn visit_mut_within<T: Visit<Type> + VisitMut<Type>>(
        &self,
        tparams: &mut Arc<TParams>,
        body: &mut T,
        f: &mut dyn FnMut(&mut Type, &TParamScope),
    ) {
        let inner = TParamScope {
            tparams,
            outer: Some(self),
            has_captured: Cell::new(false),
        };
        body.visit_mut(&mut |ty| f(ty, &inner));
        if inner.has_captured.get() {
            // An outer list can capture the same type parameter.
            self.has_captured.set(true);
            self.rename_capturing(tparams, body);
        }
    }

    fn rename_capturing<T: Visit<Type> + VisitMut<Type>>(
        &self,
        tparams: &mut Arc<TParams>,
        body: &mut T,
    ) {
        let mut mentioned = tparams.iter().cloned().collect::<SmallSet<_>>();
        body.visit(&mut |ty| {
            ty.for_each_quantified(&mut |q| {
                mentioned.insert(q.clone());
            })
        });
        let mut renames = SmallMap::new();
        let renamed = tparams
            .iter()
            .map(|q| {
                let captured = q.as_captured();
                if !mentioned.contains(&captured) {
                    return q.clone();
                }
                let copy = (1..)
                    .map(|copy| q.with_copy(copy))
                    .find(|x| !mentioned.contains(x) && !mentioned.contains(&x.as_captured()))
                    .expect("a type mentions finitely many type parameters");
                mentioned.insert(copy.clone());
                renames.insert(q.clone(), copy.clone());
                if !self.declares(q) {
                    renames.insert(captured, q.clone());
                }
                copy
            })
            .collect::<Vec<_>>();
        if !renames.is_empty() {
            *tparams = Arc::new(TParams::new(renamed));
            body.visit_mut(&mut |ty| rename(ty, &renames));
        }
    }
}

fn rename(ty: &mut Type, renames: &SmallMap<Quantified, Quantified>) {
    ty.subst_mut_fn(&mut |q| Some(Type::Quantified(Box::new(renames.get(q)?.clone()))));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ruff_python_ast::name::Name;

    use crate::callable::Callable;
    use crate::callable::ParamList;
    use crate::quantified::AnchorIndex;
    use crate::quantified::Quantified;
    use crate::quantified::QuantifiedAnchor;
    use crate::quantified::QuantifiedIdentity;
    use crate::quantified::QuantifiedKind;
    use crate::quantified::QuantifiedOrigin;
    use crate::test_type_env::test_module_key;
    use crate::type_var::PreInferenceVariance;
    use crate::types::Forallable;
    use crate::types::TParams;
    use crate::types::Type;

    fn tparam(index: u32) -> Quantified {
        Quantified::new(
            QuantifiedIdentity::new(
                test_module_key("test"),
                AnchorIndex::new(QuantifiedAnchor::None, index),
                QuantifiedOrigin::synthetic(),
            ),
            Name::new_static("T"),
            QuantifiedKind::TypeVar,
            PreInferenceVariance::Invariant,
        )
    }

    fn ty(q: &Quantified) -> Type {
        Type::Quantified(Box::new(q.clone()))
    }

    /// `[q]() -> tuple[ret]`
    fn generic(q: &Quantified, ret: Vec<Type>) -> Type {
        Forallable::Callable(Callable::list(
            ParamList::new(Vec::new()),
            Type::concrete_tuple(ret),
        ))
        .forall(Arc::new(TParams::new(vec![q.clone()])))
    }

    fn subst(mut ty: Type, from: &Quantified, to: Type) -> Type {
        ty.subst_mut_fn(&mut |q| (q == from).then(|| to.clone()));
        ty
    }

    #[test]
    fn test_list_that_would_capture_declares_a_copy() {
        let (t, v) = (tparam(0), tparam(1));
        let (v1, v2, v3) = (v.with_copy(1), v.with_copy(2), v.with_copy(3));

        // Only a list that would capture something changes.
        assert_eq!(
            subst(generic(&v, vec![ty(&v), ty(&t)]), &t, Type::None),
            generic(&v, vec![ty(&v), Type::None])
        );
        assert_eq!(
            subst(generic(&v, vec![ty(&v), ty(&t)]), &t, ty(&v)),
            generic(&v1, vec![ty(&v1), ty(&v)])
        );
        // The copy differs from everything that the type mentions.
        assert_eq!(
            subst(
                generic(&v, vec![ty(&v), ty(&t)]),
                &t,
                Type::concrete_tuple(vec![ty(&v), ty(&v1)])
            ),
            generic(
                &v2,
                vec![ty(&v2), Type::concrete_tuple(vec![ty(&v), ty(&v1)])]
            )
        );
        // The replacement declares its own `V`, and does not mention another.
        let id = generic(&v, vec![ty(&v)]);
        assert_eq!(
            subst(generic(&v, vec![ty(&v), ty(&t)]), &t, id.clone()),
            generic(&v, vec![ty(&v), id])
        );
        // Both of two nested lists would capture it.
        assert_eq!(
            subst(
                generic(&v, vec![ty(&v), generic(&v, vec![ty(&v), ty(&t)])]),
                &t,
                ty(&v)
            ),
            generic(&v2, vec![ty(&v2), generic(&v1, vec![ty(&v1), ty(&v)])])
        );
        // What the inner list declares is still told apart from what the outer one does.
        assert_eq!(
            subst(
                generic(&v1, vec![ty(&v1), generic(&v, vec![ty(&v), ty(&t)])]),
                &t,
                Type::concrete_tuple(vec![ty(&v), ty(&v1)])
            ),
            generic(
                &v3,
                vec![
                    ty(&v3),
                    generic(
                        &v2,
                        vec![ty(&v2), Type::concrete_tuple(vec![ty(&v), ty(&v1)])]
                    )
                ]
            )
        );
    }
}
