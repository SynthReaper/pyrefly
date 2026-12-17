/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

use crate::test::util::TestEnv;
use crate::testcase;

fn popen_env() -> TestEnv {
    // https://discuss.python.org/t/typemap-generalizing-overload-semantics/105440
    // The fixture models PIPE vs. no redirection and two known nonempty mode options.
    // An arbitrary int does not prove that a stream is not piped.
    let mut env = TestEnv::one_with_path(
        "popen_model",
        "popen_model.pyi",
        r#"
from typing import Final, IO, Literal
from typing_extensions import TypeForm
from shape_extensions import type_match, type_lookup

PIPE: Final[Literal[-1]] = -1

type _Pipe = Literal[-1]
type _RedirectArg = _Pipe | None
type _On = Literal[True] | None
type _Off = Literal[False] | None
type _Utf8 = Literal["utf-8"]
type _Strict = Literal["strict"]

class _Mode:
    Text = str
    Binary = bytes

@type_lookup
class ModeOf:
    # One tuple type carries all four mode inputs.
    @type_match
    def __class_getitem__(cls, opts: TypeForm[object], /) -> TypeForm[object]:
        match opts:
            case (False | None, False | None, None, None):
                return TypeForm(bytes)
            case (True, True | None, "utf-8" | None, "strict" | None) | (
                True | None, True, "utf-8" | None, "strict" | None
            ):
                return TypeForm(str)
            case (False | None, False | None, "utf-8", "strict" | None) | (
                False | None, False | None, "utf-8" | None, "strict"
            ):
                return TypeForm(str)
            case _:
                raise TypeError("unsupported mode options")

@type_lookup
class StreamOf:
    @type_match
    def __class_getitem__(
        cls, opts: tuple[TypeForm[object], TypeForm[object]], /
    ) -> TypeForm[object]:
        match opts:
            case (-1, _Mode.Text):
                return TypeForm(IO[str])
            case (-1, _Mode.Binary):
                return TypeForm(IO[bytes])
            case (None, _Mode.Text | _Mode.Binary):
                return TypeForm(None)
            case _:
                raise TypeError("unsupported redirection")

class Popen[Mode, InStream, OutStream, ErrStream]:
    stdin: InStream
    stdout: OutStream
    stderr: ErrStream
    def communicate(self) -> tuple[Mode | None, Mode | None]: ...

    def __init__[
        Text: (Literal[True], Literal[False], None) = None,
        Newlines: (Literal[True], Literal[False], None) = None,
        Encoding: (_Utf8, None) = None,
        Errors: (_Strict, None) = None,
        In: _RedirectArg = None, Out: _RedirectArg = None, Err: _RedirectArg = None,
    ](
        receiver: Popen[
            ModeOf[tuple[Text, Newlines, Encoding, Errors]],
            StreamOf[In, ModeOf[tuple[Text, Newlines, Encoding, Errors]]],
            StreamOf[Out, ModeOf[tuple[Text, Newlines, Encoding, Errors]]],
            StreamOf[Err, ModeOf[tuple[Text, Newlines, Encoding, Errors]]],
        ],
        args: list[str], /, *, text: Text = ..., universal_newlines: Newlines = ...,
        encoding: Encoding = ..., errors: Errors = ...,
        stdin: In = ..., stdout: Out = ..., stderr: Err = ...,
    ) -> None: ...

def __init__(receiver: ModeOf[tuple[None, None, None, None]], /) -> None: ...  # E: Type lookups are only allowed in return annotations

class ReceiverScope:
    def __init__(self, mode: ModeOf[tuple[None, None, None, None]], /) -> None: ...  # E: Type lookups are only allowed in return annotations
    def method(self: ModeOf[tuple[None, None, None, None]], /) -> None: ...  # E: Type lookups are only allowed in return annotations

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
    test_type_lookup_popen_constructor,
    popen_env(),
    r#"
from typing import IO, assert_type
from popen_model import PIPE, Popen

cmd = ["example"]
plain = Popen(cmd)
assert_type(plain, Popen[bytes, None, None, None])
binary = Popen(cmd, stdin=PIPE, text=False)
assert_type(binary.stdin, IO[bytes])
assert_type(binary.stdout, None)
assert_type(binary.communicate(), tuple[bytes | None, bytes | None])
text = Popen(cmd, text=True, stdin=PIPE, stderr=PIPE)
assert_type(text.stdin, IO[str])
assert_type(text.stdout, None)
assert_type(text.stderr, IO[str])
encoded = Popen(cmd, text=False, encoding="utf-8", stdout=PIPE)
assert_type(encoded.stdout, IO[str])
assert_type(Popen(cmd, errors="strict", stderr=PIPE).stderr, IO[str])
assert_type(Popen(cmd, universal_newlines=True, stdin=PIPE).stdin, IO[str])

Popen(cmd, text=False, universal_newlines=True)  # E: Cannot evaluate type lookup

def dynamic(text: bool, fd: int) -> None:
    Popen(cmd, text=text)  # E: not assignable to any of constraints  # E: Cannot evaluate type lookup
    Popen(cmd, stdin=fd)  # E: not assignable  # E: Cannot evaluate type lookup

hinted: Popen[str, IO[str], None, None] = Popen(cmd, text=True, stdin=PIPE)
assert_type(hinted.stdin, IO[str])
# An expected type must not select text mode when no mode argument was supplied.
wrong: Popen[str, None, None, None] = Popen(cmd)  # E: not assignable
"#,
);
