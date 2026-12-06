# AGENTS.md: Python bindings

Instructions for the PyO3 and maturin packages in `bindings/python/<family>`.
Also read [`../AGENTS.md`](../AGENTS.md) and the
[root `AGENTS.md`](../../AGENTS.md).

## Files of a package

| File                                     | Purpose                                                  |
| ---------------------------------------- | -------------------------------------------------------- |
| `src/lib.rs`                             | The private native module `anyformat_<family>._native`   |
| `python/anyformat_<family>/__init__.py`  | Public API of the package                                |
| `python/anyformat_<family>/_native.pyi`  | Type stub of the native module                           |
| `python/anyformat_<family>/py.typed`     | Marks the package as typed                               |
| `tests/test_<family>.py`                 | Tests with pytest                                        |
| `pyproject.toml`                         | Package metadata and maturin settings                    |
| `README.md`                              | Description of the package on PyPI                       |
| `package.json`                           | Turborepo tasks only. Private, not published to npm      |

All of these files are hand-written.

## Rules

- Register each class and function in the `#[pymodule]` function of
  `src/lib.rs`. The module name is `_native`.
- `__init__.py` imports the public names from `._native` and lists them in
  `__all__`.
- Keep `_native.pyi` in sync with `src/lib.rs`, including the docstrings.
  maturin does not generate it.
- Import the public package in tests, for example `import anyformat_image`.
  Do not import `_native` directly.
- The packages use the abi3 ABI (`abi3-py310`) and support Python 3.10 and
  later. Do not use newer Python syntax in `__init__.py` or the tests.
- The packages also support the free-threaded builds 3.14t and 3.15t. abi3
  does not support them, so the Publish workflow builds a version-specific
  wheel for each. Keep the native modules thread-safe, and do not set
  `gil_used = true` on a `#[pymodule]`: on a free-threaded Python, it
  enables the GIL. A test of each package checks that the GIL stays
  disabled. Prefer `frozen` classes, and use `OnceLock` or `Mutex` for
  state that changes.
- `.cargo/config.toml` in the repository root lets plain Cargo commands build
  these crates without linking libpython. Do not remove it, and do not set
  `PYO3_NO_PYTHON` in it: the comment in the file tells why.
- `README.md` is the project description on PyPI (`readme` in
  `pyproject.toml`). Use absolute URLs in it, because PyPI does not resolve
  relative links. When you change what a package does, update its README.
- `[tool.uv] cache-keys` in `pyproject.toml` lists the Rust sources. If a
  package starts to depend on files outside these keys, add them, or uv does
  not rebuild the extension.

## Commands

- Test one package:
  `pnpm turbo run test --filter=@swc/anyformat-<family>-python`. uv builds the
  extension module before pytest runs. uv must be installed.
- Test all packages: `pnpm turbo run test --filter='./bindings/python/*'`.
- Test with another Python, for example a free-threaded build: set
  `UV_PYTHON`, for example `UV_PYTHON=3.14t`. uv downloads the Python if it
  is not installed.
- Build a wheel: `pnpm turbo run build --filter=@swc/anyformat-<family>-python`.
  The wheel goes to `dist/`.

## Add or change a function

1. Add or change the `#[pyfunction]` in `src/lib.rs`, and register it in the
   `#[pymodule]` function.
2. Update `_native.pyi`.
3. Import the function in `__init__.py` and add it to `__all__`.
4. Add a test to `tests/test_<family>.py`.
5. Make the equivalent change in the Node.js binding. See
   [`../node/AGENTS.md`](../node/AGENTS.md).
