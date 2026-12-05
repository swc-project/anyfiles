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
| `input.js`              | Hand-written | File path and stream helpers, the same in each package |
| `__test__/*.test.mjs`   | Hand-written | Tests with `node:test`                               |

## Rules

- Do not edit `binding.js` or `binding.d.ts` by hand. Regenerate them with
  `pnpm turbo run build:debug --filter=@swc/anyformat-<family>`, and commit
  them when the native API changes. CI fails when the committed files differ
  from the generated files.
- napi-rs converts Rust `snake_case` names to `camelCase` in JavaScript, for
  example `supported_formats` to `supportedFormats`.
- `index.js` and `index.d.ts` re-export the public names of `binding.js` one
  by one. Do not re-export everything from `binding.js`, because the
  generated loader also exports internal names such as `__napiBindingTarget`.
- Import from `../index.js` in tests, not from `../binding.js`.
- `input.js` converts path arguments and implements the stream functions.
  Each package has a copy. Keep the copies equal: a change to one copy goes
  to every copy.
- Keep the `files` list of `package.json` in sync with the files that the
  package must publish.
- The packages support Node.js 18 and later. Do not use newer Node.js APIs
  in `index.js`.
- Use CommonJS (`'use strict'` and `require`) in `index.js`. Use single quotes
  and no semicolons in JavaScript files.

## Shared helpers and types

`packages/utils` (`@swc/anyformat-utils`) is the package for JavaScript
helpers and types that every binding shares. It has no exports yet. When a
binding uses it, add it to `dependencies` with the `workspace:` protocol.
`pnpm pack` in the Publish workflow replaces that protocol with the version.
Bump the version of `@swc/anyformat-utils` when you change it, because the
Publish workflow skips a version that is already published.

## Synchronous and asynchronous functions

- The default form of a Node.js function is asynchronous. A function name
  without the `Sync` suffix must return a `Promise`.
- A synchronous function must have the `Sync` suffix, for example
  `detectSync`. This is the convention of the Node.js core modules, for
  example `fs.readFile` and `fs.readFileSync`.

## Commands

- Test one package: `pnpm turbo run test --filter=@swc/anyformat-<family>`.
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
   "Synchronous and asynchronous functions" specifies.
2. Regenerate `binding.js` and `binding.d.ts`.
3. Export the function from `index.js`. Export the function and any new type
   from `index.d.ts`.
4. Add a test to `__test__/index.test.mjs`.
5. Make the equivalent change in the Python binding. See
   [`../python/AGENTS.md`](../python/AGENTS.md).
