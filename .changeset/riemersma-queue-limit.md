---
image: patch
---

Limit the Riemersma `queueSize` (`queue_size` in Python) to 1048576. A larger value now fails with an invalid-argument error. Before, a small image could use all the memory of the process.
