# AGENTS.md: bindings

- Put format logic in `crates/`. The native layer (`src/lib.rs`) only
  converts types. The hand-written layer (`index.js` and `index.d.ts`, or
  `__init__.py` and `_native.pyi`) is the public API.
- Keep the Node.js and Python packages equivalent in behavior, errors,
  defaults, and doc comments, not only in names. Write `null` in Node.js and
  `None` in Python.
- `napi build` generates `binding.js` and `binding.d.ts`. Regenerate them
  with `pnpm turbo run build:debug --filter=@swc/anyfiles-<family>` and
  commit them. Do not edit them by hand.
- maturin does not generate `_native.pyi`. Keep it equal to `src/lib.rs`,
  including the docstrings.
- Put a JavaScript helper that two or more bindings need in
  `packages/utils`. Do not copy it into a package.
- Keep the Python native modules thread-safe: they run on free-threaded
  Python without the GIL. Prefer `frozen` classes, and use `OnceLock` or
  `Mutex` for state that changes.
- The Python packages support Python 3.10. Do not use newer syntax.
- If a Python package starts to read files outside the `cache-keys` of its
  `pyproject.toml`, add them, or uv does not rebuild the extension.
