"""Check the installed extension against its stub, separately from public API tests."""

import ast
import inspect
from pathlib import Path

from anyfiles_office import _native


def check_native_stub() -> None:
    path = Path(_native.__file__).with_name("_native.pyi")
    module = ast.parse(path.read_text(encoding="utf-8"))
    declarations = {
        node.name: node for node in module.body
        if isinstance(node, (ast.FunctionDef, ast.ClassDef))
    }
    assert set(declarations) == {name for name in dir(_native) if not name.startswith("__")}
    for name, node in declarations.items():
        native = getattr(_native, name)
        if isinstance(node, ast.FunctionDef):
            assert list(inspect.signature(native).parameters) == [a.arg for a in node.args.args]
        elif name.startswith("_NativeXlsx"):
            methods = {item.name: item for item in node.body if isinstance(item, ast.FunctionDef)}
            assert set(methods) - {"__init__"} == {k for k in dir(native) if not k.startswith("__")}
            for key, stub in methods.items():
                target = native if key == "__init__" else getattr(native, key)
                params = stub.args.args[1:] if key == "__init__" else stub.args.args
                assert list(inspect.signature(target).parameters) == [a.arg for a in params], key


if __name__ == "__main__":
    check_native_stub()
