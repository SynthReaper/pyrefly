# Unchecked body of an unannotated function

With `check-unannotated-defs = false`, the body of a function without annotations is not checked,
and its errors are not reported.

## Files

`pyrefly.toml`:
```toml
check-unannotated-defs = false
```

`a.py`:
```python
import b

def f():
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

(3 builtin demands hidden)
a -> b::Load(module_exists)
```
