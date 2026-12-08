# AGENTS.md: Node.js bindings

Instructions for the napi-rs packages in `bindings/node/<family>`. Also read
[`../AGENTS.md`](../AGENTS.md) and the [root `AGENTS.md`](../../AGENTS.md).

## Files of a package

| File                    | Kind         | Purpose                                              |
| ----------------------- | ------------ | ---------------------------------------------------- |
| `src/lib.rs`            | Hand-written | Native functions and types, with `#[napi]`           |
| `binding.js`            | Generated    | Loader of the native addon, made by `napi build`     |
| `binding.d.ts`          | Generated    | Types of the native addon, made by `napi build`      |
| `index.js`              | Hand-written | Public entry point of the package                    |
| `index.d.ts`            | Hand-written | Public types of the package                          |
| `__test__/*.test.mjs`   | Hand-written | Tests with `node:test`                               |

## Rules

- Do not edit `binding.js` or `binding.d.ts` by hand. Regenerate them with
  `pnpm turbo run build:debug --filter=@swc/anyfiles-<family>`, and commit
  them when the native API changes. CI fails when the committed files differ
  from the generated files.
- napi-rs converts Rust `snake_case` names to `camelCase` in JavaScript, for
  example `supported_formats` to `supportedFormats`.
- `index.js` and `index.d.ts` re-export the public names of `binding.js` one
  by one. Do not re-export everything from `binding.js`, because the
  generated loader also exports internal names such as `__napiBindingTarget`.
- Import from `../index.js` in tests, not from `../binding.js`.
- Use the file path and stream helpers of `@swc/anyfiles-utils`
  (`toPath`, `fileFunction`, `fileFunctionSync`, and `streamFunction`). Do
  not copy them into a package.
- Keep the `files` list of `package.json` in sync with the files that the
  package must publish.
- The packages support Node.js 18 and later. Do not use newer Node.js APIs
  in `index.js`.
- Use CommonJS (`'use strict'` and `require`) in `index.js`. Use single quotes
  and no semicolons in JavaScript files.

## Panics

A Rust panic must not stop the Node.js process. Node.js calls the native
code through `extern "C"` functions, and a panic that reaches such a function
aborts the process. The crate `anyfiles_napi` (`crates/anyfiles_napi`) has
the helpers that change a panic to a JavaScript error.

- Put `catch_unwind` in the `#[napi]` attribute of each exported function,
  for example `#[napi(catch_unwind)]` or
  `#[napi(catch_unwind, ts_return_type = "...")]`. napi-rs then throws a
  JavaScript error when the function panics.
- Make each `AsyncTask` with `anyfiles_napi::async_task`, not with
  `AsyncTask::new`. The return type is `AsyncTask<PanicSafe>`. napi-rs
  does not catch a panic of a task on the thread pool. `PanicSafe` catches
  it, and the promise rejects.
- `PanicSafe` hides the type of the task, so that all the tasks of a package
  share one copy of the napi-rs code that runs a task. This makes the native
  module smaller. Because of this, napi-rs cannot find the type of the
  promise. Give it with `ts_return_type` in the `#[napi]` attribute, for
  example `#[napi(catch_unwind, ts_return_type = "Promise<number>")]`.
- The WebAssembly module aborts on a panic. A panic cannot be caught there.

## Shared helpers and types

`packages/utils` (`@swc/anyfiles-utils`) is the package for JavaScript
helpers and types that every binding shares. Put a helper there when two or
more bindings need it. `args.js` has the helpers for argument checks,
`input.js` has the helpers for file paths and streams, and `call.js` has
`wrap`, `normalizeOptions`, and `normalizeError`, which check the options of
a native function and report its errors as Node.js does.

- Each binding that uses it lists it in `dependencies` as `workspace:*`.
  `pnpm pack` in the Publish workflow replaces that protocol with the exact
  version.
- Add a changeset for `utils` when you change it (and list any affected
  format families that need the updated version). The Release workflow bumps
  its version, and the Publish workflow publishes it before the bindings.
- Add each new file to the `files` list of its `package.json`.
- Pass the `binding` object to `fileFunction`, `fileFunctionSync`, and
  `toPath`, for example `fileFunction(binding.detectFile, binding)`. When the
  WebAssembly build is loaded, these helpers make a relative path absolute,
  because WASI resolves a relative path against the root directory.
- The `test` task of each binding lists `packages/**` as a Turborepo input.
  A change to `packages/utils` makes Turborepo run the binding tests again.

## Synchronous and asynchronous functions

- The default form of a Node.js function is asynchronous. A function name
  without the `Sync` suffix must return a `Promise`.
- A synchronous function must have the `Sync` suffix, for example
  `detectSync`. This is the convention of the Node.js core modules, for
  example `fs.readFile` and `fs.readFileSync`.

## Commands

- Test one package: `pnpm turbo run test --filter=@swc/anyfiles-<family>`.
  The `test` task runs `build:debug` first, so it also regenerates
  `binding.js` and `binding.d.ts`.
- Test all packages: `pnpm turbo run test --filter='./bindings/node/*'`.
- Test all packages with the WebAssembly modules. CI runs the same commands:

  ```sh
  rustup target add wasm32-wasip1-threads
  pnpm --filter './bindings/node/*' --workspace-concurrency=1 run build:debug --target wasm32-wasip1-threads
  NAPI_RS_FORCE_WASI=error pnpm --filter './bindings/node/*' run test
  ```

  `NAPI_RS_FORCE_WASI=error` makes the loader use the WebAssembly module and
  fail when it cannot load it. The values `1` and `0` have no effect.

## Add or change a function

1. Add or change the `#[napi]` function in `src/lib.rs`. Name it as
   "Synchronous and asynchronous functions" specifies, and catch panics as
   "Panics" specifies.
2. Regenerate `binding.js` and `binding.d.ts`.
3. Export the function from `index.js`. Export the function and any new type
   from `index.d.ts`.
4. Add a test to `__test__/index.test.mjs`.
5. Make the equivalent change in the Python binding. See
   [`../python/AGENTS.md`](../python/AGENTS.md).
