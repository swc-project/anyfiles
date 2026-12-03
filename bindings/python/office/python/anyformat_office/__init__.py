"""High-performance office document processing.

This module is the public API of the anyformat-office package. The native
extension module `anyformat_office._native` implements it. Optional feature
packages will connect to the public API here.
"""

from ._native import DetectedFormat, detect, supported_formats

__all__ = ["DetectedFormat", "detect", "supported_formats"]
