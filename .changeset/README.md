# Changesets

This directory holds pending changesets for upcoming releases. Each pull request
that changes a published package adds one Markdown file here.

## Format

Create a Markdown file with a short kebab-case name, for example
`.changeset/simd-palette-search.md`:

```markdown
---
image: minor
---

Accelerate palette color search with SIMD.
```

List every component that the pull request changes in the YAML frontmatter, with
`major`, `minor`, or `patch`:

- Format families: `anyfiles`, `archive`, `audio`, `font`, `image`, `office`,
  `pdf`, `video`
  (each bumps both the Node.js and Python packages of that family).
- Plain JavaScript packages: `utils` (`@swc/anyfiles-utils`).

Write a short, user-facing summary after the closing `---`.

## Validation

Run `node .github/scripts/release.mjs check` to check all changeset files and
package version consistency.

## Release

Run the **Release** workflow on `main` with no options. It computes the highest
bump (`major` > `minor` > `patch`) for each component from these files, updates
only the affected components, removes the consumed changeset files in one
release commit, and triggers the **Publish** workflow. **Publish** builds and
publishes only the changed components and pushes `<component>@v<version>` tags
onto the release commit only after publishing succeeds.
