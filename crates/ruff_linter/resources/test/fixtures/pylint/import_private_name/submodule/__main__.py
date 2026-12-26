# Errors.
from _a import b
from c._d import e
from _f.g import h
from i import _j
from k import _l as m
import _aaa
import bbb.ccc._ddd as eee  # Panicked in https://github.com/astral-sh/ruff/pull/5920

# Non-errors.
import n
import o as _p
from q import r
from s import t as _v
from w.x import y
from z.aa import bb as _cc
from .dd import _ee  # Relative import.
from .ff._gg import hh  # Relative import.
from ._ii.jj import kk  # Relative import.
from __future__ import annotations  # __future__ is a special case.
from __main__ import main  # __main__ is a special case.
from ll import __version__  # __version__ is a special case.
from import_private_name import _top_level_secret  # Can import from self.
from import_private_name.submodule import _submodule_secret  # Can import from self.
from import_private_name.submodule.subsubmodule import (
    _subsubmodule_secret,
)  # Can import from self.

# Non-errors (used for type annotations).
from mm import _nn
from oo import _pp as qq
from _rr import ss
from tt._uu import vv
from _ww.xx import yy as zz
import _ddd as ddd

some_variable: _nn = None

def func(arg: qq) -> ss:
    pass

class Class:
    lst: list[ddd]

    def __init__(self, arg: vv) -> "zz":
        pass


def generic[T: _nn](arg: T) -> T:
    return arg

from foo.    _bar import baz

# PLC2701 exceptions: `os._exit` is considered public despite leading underscore.
from os import _exit
from os import _exit as process_exit
from another_module import _exit as another_exit
from os import _private_member
from os import _exit as os_exit, _other_private_member

# Errors: unaliased dotted imports of private names (see #30533).
import _pytest.outcomes
import foo._bar
import c._d.e
import _priv.mod

# Non-errors: public dotted imports, dunders, same-package, and `os._exit`.
import n.o
import ll.__version__
import ll.__all__
from ll import __all__
import os._exit
import import_private_name._top_level_secret
import import_private_name.submodule._submodule_secret

# Non-errors: dotted imports used exclusively for typing.
import typing_mod._PrivateType
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    import deferred_mod._DeferredType

some_annotation: typing_mod._PrivateType
other_annotation: deferred_mod._DeferredType

# Aliased dotted imports should match the unaliased cases above.
import _pytest.outcomes as pytest_outcomes
import foo._bar as imported_bar

# Errors: sibling dotted imports from the same root must all be reported.
import foo._bar
import foo.public
import _pytest.outcomes
import _pytest.fixtures

# Errors: multi-segment dotted imports.
import foo.bar._baz
import _a.b, c._d

# Non-error: suppressed with noqa.
import hidden._priv  # noqa: PLC2701

# Non-errors: typing-only dotted imports stay exempt after a sibling rebind.
import typing_shadow._Private
import typing_shadow.public
typing_shadow_value: typing_shadow._Private

if TYPE_CHECKING:
    import typing_shadow_tc._bar
    import typing_shadow_tc.public
    typing_shadow_tc_value: typing_shadow_tc._bar

# Error: runtime use of a private dotted import after a sibling rebind.
import runtime_shadow._Private
import runtime_shadow.public
print(runtime_shadow._Private)

# Non-errors: rebinding a `from` import or aliased import keeps the previous
# live-binding behavior.
from rebound_mod import _bar
_bar = 1
import rebound_alias._x as rebound_alias_x
rebound_alias_x = 1

# Errors: a non-import rebind does not make an unused private dotted import
# typing-only, even if the new binding is later used in an annotation.
import assign_shadow._Private
assign_shadow = 1
assign_shadow_value: assign_shadow._Private

import class_shadow._Private
class class_shadow:
    pass
class_shadow_value: class_shadow

import type_shadow._Private
type_shadow = int
type_shadow_value: type_shadow

# Non-error: a private sibling used only for typing stays exempt when another
# sibling is used at runtime.
import mixed_shadow._Private
import mixed_shadow.public
mixed_shadow_value: mixed_shadow._Private
print(mixed_shadow.public)

# Error: a typing use of one private sibling does not exempt an unused sibling.
import unused_shadow._Private
import unused_shadow._Other
unused_shadow_value: unused_shadow._Private

# Non-error: a nested private import matches a deeper annotation path.
import nested_shadow._Private.sub
import nested_shadow.public
nested_shadow_value: nested_shadow._Private.sub.Cls

# Error: a bare runtime reference to the root name uses every sibling.
import bare_shadow._Private
import bare_shadow.public
print(bare_shadow)
