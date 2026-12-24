# Class in the unchecked body of a `@no_type_check` function

The body of a `@no_type_check` function is not checked, and the function returns `Any`, so nothing
outside the body sees the class defined in it.

## Files

`a.py`:
```python
from typing import no_type_check
import b

@no_type_check
def f() -> None:
    class C:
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
