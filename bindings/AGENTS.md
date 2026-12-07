# AGENTS.md: bindings

Instructions for both bindings in `bindings/`. Also read the
[root `AGENTS.md`](../AGENTS.md) and the file of the language that you change:

- [`node/AGENTS.md`](node/AGENTS.md): the Node.js bindings (napi-rs).
- [`python/AGENTS.md`](python/AGENTS.md): the Python bindings (PyO3 and
  maturin).

## Two layers

Each binding has two layers:

- A native layer in Rust (`src/lib.rs`). It converts the types of the Rust
  crates to JavaScript or Python types. Keep format logic out of this layer;
  put detection in the `anyfiles` crate and processing in the family crate
  in `crates/`.
- A hand-written layer that is the public API of the package. It re-exports
  the public names of the native layer one by one. Optional feature packages
  will connect to the public API here.

Change the public API only through the hand-written layer.

## Keep Node.js and Python equivalent

The Node.js package and the Python package of a family expose the same API.
Use the naming style of each language: `supportedFormats` in JavaScript and
`supported_formats` in Python. A `null` result in JavaScript is `None` in
Python.

To design the public API of a new feature, or a large change to the API, use
the `design-binding-api` skill in `.agents/skills`. It validates the design
against the major npm and PyPI packages that the feature replaces.

To add or change a binding function, make the change in both languages:

1. Implement the function in `crates/`: detection in the family module of the
   `anyfiles` crate, and processing in the family crate.
2. Node.js: follow "Add or change a function" in
   [`node/AGENTS.md`](node/AGENTS.md).
3. Python: follow "Add or change a function" in
   [`python/AGENTS.md`](python/AGENTS.md).
4. Update the root `README.md` if the change affects the documented usage.

## Shared rules

- Each binding crate depends on `anyfiles_malloc` and has
  `use anyfiles_malloc as _;` in `src/lib.rs`. This sets mimalloc as the
  global allocator. Without the `use`, the crate does not link it.
- Each binding crate is a `cdylib` with `publish = false`, `doctest = false`,
  and `test = false`. Test the bindings through the tests of the package, not
  through `cargo test`.
- Write the same doc comment for a function in both bindings. Use `null` in
  the Node.js doc comment and `None` in the Python doc comment.
