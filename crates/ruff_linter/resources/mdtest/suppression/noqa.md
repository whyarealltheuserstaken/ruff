# `noqa` comments

## File-level Flake8 directive

A file-level `flake8: noqa` suppresses both an unused import and an unused local variable.

```toml
target-version = "py315"
lint.select = ["F401", "F841"]
```

```py
# flake8: noqa

import os


def f():
    x = 1
```

## File-level Ruff directive

A file-level `ruff: noqa` suppresses both unused imports (`F401`) and unused local variables
(`F841`).

```toml
target-version = "py315"
lint.select = ["F401", "F841"]
```

```py
# ruff: noqa

import os


def f():
    x = 1
```

## File-level code selection

```toml
target-version = "py315"
lint.select = ["F401", "F841"]
```

A file-level directive suppresses the selected unused-import diagnostics while leaving the unused
local variable visible.

```py
# ruff: noqa: F401

import os
import foo


def f():
    # snapshot: unused-variable
    x = 1
```

```snapshot
error[F841]: Local variable `x` is assigned to but never used
 --> src/mdtest_snippet.py:9:5
  |
9 |     x = 1
  |     ^
help: Remove assignment to unused variable `x`
  |
8 |     # snapshot: unused-variable
  -     x = 1
9 +     pass
  |
note: This is an unsafe fix and may change runtime behavior
```

## Wrapped function definitions

A `# noqa` on the closing line of a wrapped `def` or `async def` header suppresses a diagnostic
reported on the function name. The same diagnostic is still suppressed when the `# noqa` stays on
the opening line. See <https://github.com/astral-sh/ruff/issues/4244>.

```toml
target-version = "py315"
lint.select = ["PLR0913", "RUF100"]
```

```py
def closing_line(
    a, b, c, d, e, f
):  # noqa: PLR0913
    pass


async def async_closing_line(
    a, b, c, d, e, f
):  # noqa: PLR0913
    pass


def return_annotation(
    a, b, c, d, e, f
) -> None:  # noqa: PLR0913
    pass


def opening_line(  # noqa: PLR0913
    a, b, c, d, e, f
):
    pass


def single_line(a, b, c, d, e, f):  # noqa: PLR0913
    pass


def generic_closing_line[T](
    a: T, b: T, c: T, d: T, e: T, f: T
):  # noqa: PLR0913
    pass
```

`PLR0913` is reported on the function name, so a `# noqa` on a parameter line does not suppress it
and is unused.

```py
# snapshot: too-many-parameters
def unused_parameter_noqa(
    a, b, c, d, e,  # snapshot: unused-suppression-comment # noqa: PLR0913
    f,
):
    pass
```

```snapshot
error[PLR0913]: Too many parameters in function definition (6 > 5)
  --> src/mdtest_snippet.py:34:5
   |
34 | def unused_parameter_noqa(
   |     ^^^^^^^^^^^^^^^^^^^^^

error[RUF100]: Unused `noqa` directive (unused: `PLR0913`)
  --> src/mdtest_snippet.py:35:60
   |
35 |     a, b, c, d, e,  # snapshot: unused-suppression-comment # noqa: PLR0913
   |                                                            ^^^^^^^^^^^^^^^
help: Remove unused `noqa` directive
   |
34 | def unused_parameter_noqa(
   -     a, b, c, d, e,  # snapshot: unused-suppression-comment # noqa: PLR0913
35 +     a, b, c, d, e,  # snapshot: unused-suppression-comment
36 |     f,
   |
```

A `# noqa` on the closing line is unused when the function does not violate the rule.

```py
def unused_closing_noqa(
    a, b
):  # snapshot: unused-suppression-comment # noqa: PLR0913
    pass
```

```snapshot
error[RUF100]: Unused `noqa` directive (unused: `PLR0913`)
  --> src/mdtest_snippet.py:41:44
   |
41 | ):  # snapshot: unused-suppression-comment # noqa: PLR0913
   |                                            ^^^^^^^^^^^^^^^
help: Remove unused `noqa` directive
   |
40 |     a, b
   - ):  # snapshot: unused-suppression-comment # noqa: PLR0913
41 + ):  # snapshot: unused-suppression-comment
42 |     pass
   |
```

Decorators, methods, and nested functions use the same closing-line rule.

```py
def decorator(func):
    return func


@decorator
def decorated(
    a, b, c, d, e, f
):  # noqa: PLR0913
    pass


class Example:
    def method(
        self, a, b, c, d, e, f
    ):  # noqa: PLR0913
        pass


def outer():
    def nested(
        a, b, c, d, e, f
    ):  # noqa: PLR0913
        pass
```

## Closing-line `noqa` suppresses other function-name diagnostics

A closing-line `# noqa` also suppresses other diagnostics reported on the function name.

```toml
target-version = "py315"
lint.select = ["ANN201", "D103", "C901", "RUF100"]
lint.pydocstyle.convention = "google"

[lint.mccabe]
max-complexity = 1
```

```py
def missing_annotation(
    a, b
):  # noqa: ANN201
    """Return `a`."""
    return a


def missing_docstring(
    a, b
) -> int:  # noqa: D103
    return a


def too_complex(
    a, b
) -> int:  # noqa: C901
    """Return `a` or `b`."""
    if a:
        return b
    return a
```

## Wrapped header `noqa` does not cover the function body

A `# noqa` on a wrapped header does not suppress diagnostics in the function body.

```toml
target-version = "py315"
lint.select = ["F841", "RUF100"]
```

```py
def body_diagnostic(
    a, b
):  # snapshot: unused-suppression-comment # noqa: F841
    unused = 1  # snapshot: unused-variable
```

```snapshot
error[RUF100]: Unused `noqa` directive (unused: `F841`)
 --> src/mdtest_snippet.py:3:44
  |
3 | ):  # snapshot: unused-suppression-comment # noqa: F841
  |                                            ^^^^^^^^^^^^
help: Remove unused `noqa` directive
  |
2 |     a, b
  - ):  # snapshot: unused-suppression-comment # noqa: F841
3 + ):  # snapshot: unused-suppression-comment
4 |     unused = 1  # snapshot: unused-variable
  |

error[F841]: Local variable `unused` is assigned to but never used
 --> src/mdtest_snippet.py:4:5
  |
4 |     unused = 1  # snapshot: unused-variable
  |     ^^^^^^
help: Remove assignment to unused variable `unused`
  |
3 | ):  # snapshot: unused-suppression-comment # noqa: F841
  -     unused = 1  # snapshot: unused-variable
4 +     pass  # snapshot: unused-variable
  |
note: This is an unsafe fix and may change runtime behavior
```

## Wrapped header `noqa` does not cover inner comments or parameters

A `# noqa` on the closing line of a wrapped `def` does not suppress diagnostics on comments or
parameters inside the header.

```toml
target-version = "py315"
lint.select = ["TD002", "E501", "B006", "ARG001", "F821", "RUF100"]
```

```py
def inner_header_diagnostics(
    # error: [missing-todo-author]
    # TODO: missing author
    # error: [line-too-long]
    # this comment is deliberately longer than the default eighty-eight character line length limit
    # error: [unused-function-parameter]
    unused,
    # error: [mutable-parameter-default]
    values=[],
    # error: [undefined-name]
    default=undefined_name,
):  # error: [unused-suppression-comment] # noqa
    return values, default
```

## Wrapped header `noqa` does not cover commented-out code

A `# noqa` on the closing line of a wrapped `def` does not suppress `ERA001` on a comment inside
the header.

```toml
target-version = "py315"
lint.select = ["ERA001", "RUF100"]
```

```py
def commented_header(
    # snapshot:
    # print(1)
):  # snapshot: unused-suppression-comment # noqa: ERA001
    pass
```

```snapshot
error[ERA001]: Found commented-out code
 --> src/mdtest_snippet.py:3:5
  |
3 |     # print(1)
  |     ^^^^^^^^^^
help: Remove commented-out code
  |
2 |     # snapshot:
  -     # print(1)
3 | ):  # snapshot: unused-suppression-comment # noqa: ERA001
  |
note: This suggestion may be incorrect or produce invalid syntax. It requires manual review and cannot be applied automatically

error[RUF100]: Unused `noqa` directive (unused: `ERA001`)
 --> src/mdtest_snippet.py:4:44
  |
4 | ):  # snapshot: unused-suppression-comment # noqa: ERA001
  |                                            ^^^^^^^^^^^^^^
help: Remove unused `noqa` directive
  |
3 |     # print(1)
  - ):  # snapshot: unused-suppression-comment # noqa: ERA001
4 + ):  # snapshot: unused-suppression-comment
5 |     pass
  |
```

## Closing-line `noqa` does not apply to other multiline statements

A `# noqa` on the last line of a wrapped call, list, dict, `if`, or `with` statement does not
suppress a diagnostic on an earlier line. The same is true when a semicolon places an earlier
statement on the opening line.

```toml
target-version = "py315"
lint.select = ["F821", "RUF100"]
```

```py
def foo(*args):
    return args


foo(
    undefined_call  # snapshot: undefined-name
)  # snapshot: unused-suppression-comment # noqa: F821

values = [
    undefined_list  # snapshot: undefined-name
]  # snapshot: unused-suppression-comment # noqa: F821

mapping = {
    "key": undefined_dict  # snapshot: undefined-name
}  # snapshot: unused-suppression-comment # noqa: F821

if (
    undefined_if  # snapshot: undefined-name
):  # snapshot: unused-suppression-comment # noqa: F821
    pass

with (
    undefined_with  # snapshot: undefined-name
):  # snapshot: unused-suppression-comment # noqa: F821
    pass

x = undefined_semi; y = (  # snapshot: undefined-name
    1
)  # snapshot: unused-suppression-comment # noqa: F821
```

```snapshot
error[F821]: Undefined name `undefined_call`
 --> src/mdtest_snippet.py:6:5
  |
6 |     undefined_call  # snapshot: undefined-name
  |     ^^^^^^^^^^^^^^

error[RUF100]: Unused `noqa` directive (unused: `F821`)
 --> src/mdtest_snippet.py:7:43
  |
7 | )  # snapshot: unused-suppression-comment # noqa: F821
  |                                           ^^^^^^^^^^^^
help: Remove unused `noqa` directive
  |
6 |     undefined_call  # snapshot: undefined-name
  - )  # snapshot: unused-suppression-comment # noqa: F821
7 + )  # snapshot: unused-suppression-comment
8 |
  |

error[F821]: Undefined name `undefined_list`
  --> src/mdtest_snippet.py:10:5
   |
10 |     undefined_list  # snapshot: undefined-name
   |     ^^^^^^^^^^^^^^

error[RUF100]: Unused `noqa` directive (unused: `F821`)
  --> src/mdtest_snippet.py:11:43
   |
11 | ]  # snapshot: unused-suppression-comment # noqa: F821
   |                                           ^^^^^^^^^^^^
help: Remove unused `noqa` directive
   |
10 |     undefined_list  # snapshot: undefined-name
   - ]  # snapshot: unused-suppression-comment # noqa: F821
11 + ]  # snapshot: unused-suppression-comment
12 |
   |

error[F821]: Undefined name `undefined_dict`
  --> src/mdtest_snippet.py:14:12
   |
14 |     "key": undefined_dict  # snapshot: undefined-name
   |            ^^^^^^^^^^^^^^

error[RUF100]: Unused `noqa` directive (unused: `F821`)
  --> src/mdtest_snippet.py:15:43
   |
15 | }  # snapshot: unused-suppression-comment # noqa: F821
   |                                           ^^^^^^^^^^^^
help: Remove unused `noqa` directive
   |
14 |     "key": undefined_dict  # snapshot: undefined-name
   - }  # snapshot: unused-suppression-comment # noqa: F821
15 + }  # snapshot: unused-suppression-comment
16 |
   |

error[F821]: Undefined name `undefined_if`
  --> src/mdtest_snippet.py:18:5
   |
18 |     undefined_if  # snapshot: undefined-name
   |     ^^^^^^^^^^^^

error[RUF100]: Unused `noqa` directive (unused: `F821`)
  --> src/mdtest_snippet.py:19:44
   |
19 | ):  # snapshot: unused-suppression-comment # noqa: F821
   |                                            ^^^^^^^^^^^^
help: Remove unused `noqa` directive
   |
18 |     undefined_if  # snapshot: undefined-name
   - ):  # snapshot: unused-suppression-comment # noqa: F821
19 + ):  # snapshot: unused-suppression-comment
20 |     pass
   |

error[F821]: Undefined name `undefined_with`
  --> src/mdtest_snippet.py:23:5
   |
23 |     undefined_with  # snapshot: undefined-name
   |     ^^^^^^^^^^^^^^

error[RUF100]: Unused `noqa` directive (unused: `F821`)
  --> src/mdtest_snippet.py:24:44
   |
24 | ):  # snapshot: unused-suppression-comment # noqa: F821
   |                                            ^^^^^^^^^^^^
help: Remove unused `noqa` directive
   |
23 |     undefined_with  # snapshot: undefined-name
   - ):  # snapshot: unused-suppression-comment # noqa: F821
24 + ):  # snapshot: unused-suppression-comment
25 |     pass
   |

error[F821]: Undefined name `undefined_semi`
  --> src/mdtest_snippet.py:27:5
   |
27 | x = undefined_semi; y = (  # snapshot: undefined-name
   |     ^^^^^^^^^^^^^^

error[RUF100]: Unused `noqa` directive (unused: `F821`)
  --> src/mdtest_snippet.py:29:43
   |
29 | )  # snapshot: unused-suppression-comment # noqa: F821
   |                                           ^^^^^^^^^^^^
help: Remove unused `noqa` directive
   |
28 |     1
   - )  # snapshot: unused-suppression-comment # noqa: F821
29 + )  # snapshot: unused-suppression-comment
   |
```

## A trailing comment is not a file-wide directive

A `# ruff: noqa` following a statement does not suppress diagnostics elsewhere in the file or on
that statement. Ruff still offers the safe import deletion and unsafe unused-variable fix.

```toml
target-version = "py315"
lint.select = ["F401", "F841"]
```

```py
# snapshot: unused-import
import os  # ruff: noqa: F401


def f():
    # snapshot: unused-variable
    x = 1
```

```snapshot
error[F401]: `os` imported but unused
 --> src/mdtest_snippet.py:2:8
  |
2 | import os  # ruff: noqa: F401
  |        ^^
help: Remove unused import: `os`
  |
1 | # snapshot: unused-import
  - import os  # ruff: noqa: F401
2 |
  |

error[F841]: Local variable `x` is assigned to but never used
 --> src/mdtest_snippet.py:7:5
  |
7 |     x = 1
  |     ^
help: Remove assignment to unused variable `x`
  |
6 |     # snapshot: unused-variable
  -     x = 1
7 +     pass
  |
note: This is an unsafe fix and may change runtime behavior
```
