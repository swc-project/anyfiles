---
office: patch
---

Return an error when a named style update meets a style that refers to a missing style record. Before, the update panicked for the `Normal` style and skipped other styles without an error.
