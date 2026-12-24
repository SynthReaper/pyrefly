# Unchecked body of a `@no_type_check` function

The body of a `@no_type_check` function is not checked, and its errors are not reported.

## Files

`a.py`:
```python
from typing import no_type_check
import b

@no_type_check
def f() -> None:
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

(8 builtin demands hidden)
a -> b::Load(module_exists)
```
