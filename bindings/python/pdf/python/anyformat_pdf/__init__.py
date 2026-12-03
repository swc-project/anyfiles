"""High-performance PDF processing.

This module is the public API of the anyformat-pdf package. The native
extension module `anyformat_pdf._native` implements it. Optional feature
packages will connect to the public API here.
"""

from ._native import detect_version, is_pdf

__all__ = ["detect_version", "is_pdf"]
