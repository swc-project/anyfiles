---
utils: patch
---

Keep the stack of an asynchronous error unchanged when `Error.stackTraceLimit` is 0, instead of adding a trailing character.
