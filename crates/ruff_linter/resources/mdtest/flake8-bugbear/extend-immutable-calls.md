# `extend-immutable-calls` and relative imports

`lint.flake8-bugbear.extend-immutable-calls` matches the absolute qualified name of a call.
Relative imports must resolve to that same name, including imports from sub-packages and
implicit namespace packages without `__init__.py`.

```toml
lint.select = ["B006", "B008", "B039", "RUF009"]
lint.flake8-bugbear.extend-immutable-calls = ["package.custom_field.custom_field"]
```

## Same-package relative import

A relative import from the package root resolves to `package.custom_field.custom_field`.

`package/works.py`:

```py
from contextvars import ContextVar
from dataclasses import dataclass

from .custom_field import custom_field


@dataclass
class A:
    some_field: list[int] = custom_field()


def f(values: list[int] = custom_field()):
    return values


def g(values: custom_field = []):
    return values


ContextVar("cv", default=custom_field())
```

## Relative import from a sub-package

`from ..custom_field` in a sub-package resolves to the same absolute name
([#18358](https://github.com/astral-sh/ruff/issues/18358)).

`package/sub_package/does_not_work.py`:

```py
from contextvars import ContextVar
from dataclasses import dataclass

from ..custom_field import custom_field


@dataclass
class A:
    some_field: list[int] = custom_field()


def f(values: list[int] = custom_field()):
    return values


def g(values: custom_field = []):
    return values


ContextVar("cv", default=custom_field())
```

## Aliased relative import

An alias does not change the imported qualified name.

`package/sub_package/aliased.py`:

```py
from dataclasses import dataclass

from ..custom_field import custom_field as cf


@dataclass
class A:
    some_field: list[int] = cf()


def f(values: list[int] = cf()):
    return values
```

## Absolute import from a sub-package

`package/sub_package/absolute.py`:

```py
from dataclasses import dataclass

from package.custom_field import custom_field


@dataclass
class A:
    some_field: list[int] = custom_field()
```

## Non-matching relative import

A relative import of a different function is still reported.

`package/sub_package/other.py`:

```py
from dataclasses import dataclass

from ..other_field import custom_field


@dataclass
class A:
    # error: [function-call-in-dataclass-field-default]
    some_field: list[int] = custom_field()


# error: [function-call-in-parameter-default]
def f(values: list[int] = custom_field()):
    return values
```

## Deeply nested relative import

`package/sub_package/nested/deep.py`:

```py
from dataclasses import dataclass

from ...custom_field import custom_field


@dataclass
class A:
    some_field: list[int] = custom_field()


def f(values: list[int] = custom_field()):
    return values
```
