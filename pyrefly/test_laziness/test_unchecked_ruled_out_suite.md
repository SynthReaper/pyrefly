# Unchecked suite that a static test rules out

The call in the assignment in the suite runs only at runtime, not when type checking, and its errors are not reported.

## Files

`a.py`:
```python
from typing import TYPE_CHECKING
import b

def f() -> None:
    if not TYPE_CHECKING:
        value = b.helper()
```

`b.py`:
```python
def helper() -> int: return 1
```

## Check `a.py`

```expected
a: Solutions
b: Load

(87 builtin demands hidden)
a -> b::Load(module_exists)
```
