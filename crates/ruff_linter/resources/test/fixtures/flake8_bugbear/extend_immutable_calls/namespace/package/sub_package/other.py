from dataclasses import dataclass

from ..other_field import custom_field


@dataclass
class A:
    some_field: list[int] = custom_field()
