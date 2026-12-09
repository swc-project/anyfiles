# AGENTS.md: documentation site

Cloudflare Pages (project `anyformat`) deploys this site to
<https://anyfiles.swc.rs> from `main`, and previews from other branches. A
redirect rule of the `swc.rs` zone sends <https://anyformat.swc.rs> to the
same path on the new domain. The build settings are in the Cloudflare
dashboard, not in this repository:

- Build command: `pnpm install --frozen-lockfile --filter @swc/anyfiles-docs && pnpm --filter @swc/anyfiles-docs build`
- Build output directory: `apps/docs/dist`
- Environment variables: `NODE_VERSION=24`, `PNPM_VERSION=12.18.0`, and
  `SKIP_DEPENDENCY_INSTALL=1`. Without `SKIP_DEPENDENCY_INSTALL`, Pages
  finds the root `pyproject.toml` and tries to install it with pip.

If you change `packageManager` in `package.json`, also change `PNPM_VERSION`
in the dashboard.
