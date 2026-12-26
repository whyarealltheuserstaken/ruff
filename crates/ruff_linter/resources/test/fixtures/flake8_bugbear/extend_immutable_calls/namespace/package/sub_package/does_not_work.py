from dataclasses import dataclass

from ..custom_field import custom_field


@dataclass
class A:
    some_field: list[int] = custom_field()
