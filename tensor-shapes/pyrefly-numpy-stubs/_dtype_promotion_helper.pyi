# Copyright (c) Meta Platforms, Inc. and affiliates.
#
# This source code is licensed under the MIT license found in the
# LICENSE file in the root directory of this source tree.

"""Isolated NumPy binary dtype-promotion stub using `@type_lookup`.

Maps whole `np.dtype[...]` operand types directly into `ndarray`'s unbounded
second type parameter. Shape broadcasting stays independent.

Array promotion rules: https://numpy.org/doc/2.2/reference/arrays.promotion.html
"""

from typing import Any

import numpy as np
from shape_extensions import (
    broadcast as _broadcast_shape,
    IntTuple,
    type_lookup,
    type_match,
)
from typing_extensions import TypeForm

class _D:
    I32 = np.dtype[np.int32]
    I64 = np.dtype[np.int64]
    F32 = np.dtype[np.float32]
    F64 = np.dtype[np.float64]

@type_lookup
class PromoteDType:
    @type_match
    def __class_getitem__(
        cls, args: tuple[TypeForm[object], TypeForm[object]], /
    ) -> TypeForm[object]:
        match args:
            case (_D.I32, _D.I32):
                return TypeForm(_D.I32)
            case (_D.I32 | _D.I64, _D.I64) | (_D.I64, _D.I32):
                return TypeForm(_D.I64)
            case (_D.F32, _D.F32):
                return TypeForm(_D.F32)
            case (_D.I32 | _D.I64, _D.F32) | (_D.F32, _D.I32 | _D.I64):
                return TypeForm(_D.F64)
            case (_D.F64, _D.I32 | _D.I64 | _D.F32 | _D.F64) | (
                _D.I32 | _D.I64 | _D.F32,
                _D.F64,
            ):
                return TypeForm(_D.F64)
            case _:
                raise TypeError("unsupported dtype pair")

# After: define `PromoteDType` once and reuse it across two binary ops.
def add[S1: IntTuple, S2: IntTuple, D1, D2](
    x: np.ndarray[S1, D1],
    y: np.ndarray[S2, D2],
) -> np.ndarray[_broadcast_shape(S1, S2), PromoteDType[D1, D2]]: ...
def sub[S1: IntTuple, S2: IntTuple, D1, D2](
    x: np.ndarray[S1, D1],
    y: np.ndarray[S2, D2],
) -> np.ndarray[_broadcast_shape(S1, S2), PromoteDType[D1, D2]]: ...
def keep[S: IntTuple, D](x: np.ndarray[S, D]) -> np.ndarray[S, D]: ...

# Before: intentionally lossy illustrative signatures that retain only `D1`.
def before_add[S1: IntTuple, S2: IntTuple, D1](
    x: np.ndarray[S1, D1],
    y: np.ndarray[S2, Any],
) -> np.ndarray[_broadcast_shape(S1, S2), D1]: ...
def before_sub[S1: IntTuple, S2: IntTuple, D1](
    x: np.ndarray[S1, D1],
    y: np.ndarray[S2, Any],
) -> np.ndarray[_broadcast_shape(S1, S2), D1]: ...
