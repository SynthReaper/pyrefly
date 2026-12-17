/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

use pyrefly_config::error_kind::ErrorKind;
use pyrefly_config::error_kind::Severity;

use crate::state::require::Require;
use crate::test::util::TestEnv;
use crate::testcase;

fn match_env() -> TestEnv {
    let mut env = TestEnv::one_with_path(
        "match_lookup",
        "match_lookup.py",
        r#"
from typing import Literal
from typing_extensions import TypeForm
from shape_extensions import type_match, type_lookup

class Keys:
    ints = Literal[1, 2]

@type_lookup
class Pick:
    @type_match
    def __class_getitem__(cls, arg: TypeForm[object], /) -> TypeForm[object]:
        match arg:
            case Keys.ints:
                return TypeForm(str)
            case _:
                return TypeForm(bytes)

def read[T](x: T) -> Pick[T]: ...
"#,
    );
    env.add_with_path(
        "shape_extensions",
        "shape_extensions.pyi",
        "def type_lookup[T: type](cls: T, /) -> T: ...\ndef type_match[F](fn: F, /) -> F: ...",
    );
    env
}

testcase!(
    test_type_lookup_match_wildcards_use_declared_domains,
    match_env().with_error(ErrorKind::UnreachableMatchCase, Severity::Ignore),
    r#"
from typing import Literal, assert_type
from typing_extensions import TypeForm
from shape_extensions import type_match, type_lookup

@type_lookup
class Pair:
    @type_match
    def __class_getitem__(cls, args: tuple[TypeForm[int], TypeForm[Literal[1, 2]]], /) -> TypeForm[object]:
        match args:
            case (_, 1):
                return TypeForm(str)
            case _:
                return TypeForm(bytes)

@type_lookup
class TupleInput:
    @type_match
    def __class_getitem__(cls, arg: TypeForm[tuple[tuple[int, str], Literal[1, 2]]], /) -> TypeForm[object]:
        match arg:
            case ((_, _), 1):
                return TypeForm(str)
            case _:
                return TypeForm(bytes)

def pair_hit() -> Pair[int, Literal[1]]: ...
def pair_fallback() -> Pair[int, Literal[2]]: ...
def tuple_hit() -> TupleInput[tuple[tuple[int, str], Literal[1]]]: ...
def tuple_fallback() -> TupleInput[tuple[tuple[int, str], Literal[2]]]: ...
def out_of_domain() -> Pair[str, Literal[1]]: ...  # E: Cannot evaluate type lookup

assert_type(pair_hit(), str)
assert_type(pair_fallback(), bytes)
assert_type(tuple_hit(), str)
assert_type(tuple_fallback(), bytes)
"#,
);

testcase!(
    test_type_lookup_match_specialization,
    match_env(),
    r#"
from typing import Any, Literal, assert_type
from match_lookup import Pick, read

# The imported table resolves its dotted names in the declaring module.
class Keys:
    ints = Literal[3]

def check(i: Literal[1], other: Literal[3], both: Literal[1, 2], dynamic: Any) -> None:
    assert_type(read(i), str)
    assert_type(read(other), bytes)
    assert_type(read(both), str)
    assert_type(read(dynamic), Any)

# Value expressions still use the ordinary method signature.
from typing_extensions import TypeForm
assert_type(Pick.__class_getitem__(TypeForm(Literal[1])), TypeForm[object])
"#,
);

testcase!(
    test_type_lookup_match_diagnoses_skipped_body,
    {
        let mut env = TestEnv::new_skip_check_no_infer().with_run_require(Require::Errors);
        env.add_with_path(
            "shape_extensions",
            "shape_extensions.pyi",
            "def type_match[F](fn: F, /) -> F: ...",
        );
        env
    },
    r#"
from typing_extensions import TypeForm
from shape_extensions import type_match

class MissingAnnotations:
    @type_match
    def __class_getitem__(cls, arg, /):  # E: @type_match requires a type-annotated body
        match arg:
            case _:
                return TypeForm(str)
"#,
);

testcase!(
    test_type_lookup_match_rejects_non_declarative_bodies,
    match_env(),
    r#"
from shape_extensions import type_match, type_lookup
from typing_extensions import TypeForm

@type_lookup
class Guarded:
    @type_match
    def __class_getitem__(cls, arg: TypeForm[object], /) -> TypeForm[object]:  # E: @type_match requires
        match arg:
            case _ if arg is not None:
                return TypeForm(str)
            case _:
                return TypeForm(bytes)

@type_lookup
class NotATypeFormCall:
    @type_match
    def __class_getitem__(cls, arg: TypeForm[object], /) -> TypeForm[object]:
        match arg:
            case _:
                return str  # E: Invalid @type_match: return `TypeForm(...)`

class Unmarked:
    @type_match
    def __class_getitem__(cls, arg: TypeForm[object], /) -> TypeForm[object]:  # E: @type_match requires a class marked with @type_lookup
        match arg:
            case _:
                return TypeForm(str)
"#,
);
