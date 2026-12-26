from dataclasses import dataclass

from ..custom_field import custom_field as cf


@dataclass
class A:
    some_field: list[int] = cf()
