"""Perceptual hash classes and functions."""

from __future__ import annotations

from typing import Any, Sequence

from ._common import (
    HashAlgorithm,
    HashWavelet,
    _Frozen,
    _HASH_ALGORITHMS,
    _HASH_ALGORITHM_INDEX,
    _HASH_WAVELETS,
    _HASH_WAVELET_INDEX,
    _MAX_BIN_BITS,
    _MAX_HASH_IMAGE_SIZE,
    _MAX_HASH_SIZE,
    _MAX_U32,
    _OP_HASH_DISTANCE,
    _OP_HASH_FROM_HEX,
    _OP_HASH_IMAGE,
    _int_in_range,
    _invoke,
    _item_format,
    _parse_bool,
    _parse_name,
)
from ._types import DecodeOptions, _check_decode_options, _input_native


def _build_hash_spec(
    algorithm: Any,
    hash_size: Any,
    high_freq_factor: Any,
    image_scale: Any,
    wavelet: Any,
    remove_max_haar_ll: Any,
    bin_bits: Any,
) -> tuple[int, int | None, int | None, int | None, int | None, bool | None, int | None]:
    alg = _parse_name("algorithm", algorithm, _HASH_ALGORITHMS, _HASH_ALGORITHM_INDEX)
    hs = None if hash_size is None else _int_in_range("hash_size", hash_size, 2, _MAX_HASH_SIZE)
    hff = (
        None
        if high_freq_factor is None
        else _int_in_range("high_freq_factor", high_freq_factor, 1, _MAX_HASH_IMAGE_SIZE)
    )
    scale = (
        None
        if image_scale is None
        else _int_in_range("image_scale", image_scale, 1, _MAX_HASH_IMAGE_SIZE)
    )
    wav = (
        None
        if wavelet is None
        else _parse_name("wavelet", wavelet, _HASH_WAVELETS, _HASH_WAVELET_INDEX)
    )
    rm = (
        None
        if remove_max_haar_ll is None
        else _parse_bool("remove_max_haar_ll", remove_max_haar_ll)
    )
    bb = None if bin_bits is None else _int_in_range("bin_bits", bin_bits, 1, _MAX_BIN_BITS)
    return (alg, hs, hff, scale, wav, rm, bb)


class HashSpec(_Frozen):
    """The algorithm and the options of one hash of `hash_image`."""

    __slots__ = (
        "_algorithm",
        "_hash_size",
        "_high_freq_factor",
        "_image_scale",
        "_wavelet",
        "_remove_max_haar_ll",
        "_bin_bits",
    )

    def __init__(
        self,
        algorithm: HashAlgorithm,
        *,
        hash_size: int | None = None,
        high_freq_factor: int | None = None,
        image_scale: int | None = None,
        wavelet: HashWavelet | None = None,
        remove_max_haar_ll: bool | None = None,
        bin_bits: int | None = None,
    ) -> None:
        alg, hs, hff, scale, wav, rm, bb = _build_hash_spec(
            algorithm, hash_size, high_freq_factor, image_scale, wavelet, remove_max_haar_ll, bin_bits
        )
        object.__setattr__(self, "_algorithm", alg)
        object.__setattr__(self, "_hash_size", hs)
        object.__setattr__(self, "_high_freq_factor", hff)
        object.__setattr__(self, "_image_scale", scale)
        object.__setattr__(self, "_wavelet", wav)
        object.__setattr__(self, "_remove_max_haar_ll", rm)
        object.__setattr__(self, "_bin_bits", bb)

    def _to_native(self) -> tuple[Any, ...]:
        return (
            self._algorithm,
            self._hash_size,
            self._high_freq_factor,
            self._image_scale,
            self._wavelet,
            self._remove_max_haar_ll,
            self._bin_bits,
        )

    @property
    def algorithm(self) -> HashAlgorithm:
        """The algorithm."""
        return _HASH_ALGORITHMS[self._algorithm]  # type: ignore[return-value]

    @property
    def hash_size(self) -> int | None:
        """The hash size, or `None` for the default."""
        return self._hash_size

    @property
    def high_freq_factor(self) -> int | None:
        """The high-frequency factor, or `None` for the default."""
        return self._high_freq_factor

    @property
    def image_scale(self) -> int | None:
        """The image scale, or `None` for the default."""
        return self._image_scale

    @property
    def wavelet(self) -> HashWavelet | None:
        """The wavelet, or `None` for the default."""
        return None if self._wavelet is None else _HASH_WAVELETS[self._wavelet]  # type: ignore[return-value]

    @property
    def remove_max_haar_ll(self) -> bool | None:
        """Whether to remove the lowest Haar frequency, or `None` for the default."""
        return self._remove_max_haar_ll

    @property
    def bin_bits(self) -> int | None:
        """The bits of each bin, or `None` for the default."""
        return self._bin_bits

    def __getnewargs_ex__(self) -> tuple[tuple[str], dict[str, Any]]:
        return (
            (_HASH_ALGORITHMS[self._algorithm],),
            {
                "hash_size": self._hash_size,
                "high_freq_factor": self._high_freq_factor,
                "image_scale": self._image_scale,
                "wavelet": None if self._wavelet is None else _HASH_WAVELETS[self._wavelet],
                "remove_max_haar_ll": self._remove_max_haar_ll,
                "bin_bits": self._bin_bits,
            },
        )

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        return (
            _rebuild_hash_spec,
            (
                _HASH_ALGORITHMS[self._algorithm],
                self._hash_size,
                self._high_freq_factor,
                self._image_scale,
                None if self._wavelet is None else _HASH_WAVELETS[self._wavelet],
                self._remove_max_haar_ll,
                self._bin_bits,
            ),
        )

    def __repr__(self) -> str:
        parts = [f"'{_HASH_ALGORITHMS[self._algorithm]}'"]
        if self._hash_size is not None:
            parts.append(f"hash_size={self._hash_size}")
        if self._high_freq_factor is not None:
            parts.append(f"high_freq_factor={self._high_freq_factor}")
        if self._image_scale is not None:
            parts.append(f"image_scale={self._image_scale}")
        if self._wavelet is not None:
            parts.append(f"wavelet='{_HASH_WAVELETS[self._wavelet]}'")
        if self._remove_max_haar_ll is not None:
            parts.append(f"remove_max_haar_ll={self._remove_max_haar_ll}")
        if self._bin_bits is not None:
            parts.append(f"bin_bits={self._bin_bits}")
        return f"HashSpec({', '.join(parts)})"


# Translates the bytes 0 and 1 to the digits "0" and "1".
_BIT_DIGITS = bytes.maketrans(b"\x00\x01", b"01")


class ImageHash(_Frozen):
    """A perceptual hash: a matrix of bits."""

    __slots__ = ("_algorithm", "_rows", "_columns", "_hex")

    def __init__(
        self,
        hex: str,
        *,
        rows: int | None = None,
        columns: int | None = None,
        algorithm: HashAlgorithm | None = None,
    ) -> None:
        if not isinstance(hex, str):
            raise TypeError(f"hex must be a str, not {type(hex).__name__}")
        r = None if rows is None else _int_in_range("rows", rows, 1, _MAX_U32)
        c = None if columns is None else _int_in_range("columns", columns, 1, _MAX_U32)
        alg = (
            None
            if algorithm is None
            else _parse_name("algorithm", algorithm, _HASH_ALGORITHMS, _HASH_ALGORITHM_INDEX)
        )
        raw = _invoke(_OP_HASH_FROM_HEX, (hex, r, c, alg))
        object.__setattr__(self, "_algorithm", raw[0])
        object.__setattr__(self, "_rows", raw[1])
        object.__setattr__(self, "_columns", raw[2])
        object.__setattr__(self, "_hex", raw[3])

    @classmethod
    def _from_native(cls, raw: tuple[str | None, int, int, str]) -> ImageHash:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_algorithm", raw[0])
        object.__setattr__(obj, "_rows", raw[1])
        object.__setattr__(obj, "_columns", raw[2])
        object.__setattr__(obj, "_hex", raw[3])
        return obj

    @staticmethod
    def from_array(bits: Any, *, algorithm: HashAlgorithm | None = None) -> ImageHash:
        """Makes a hash from a matrix of bits, for example the NumPy array
        `hash` of an imagehash `ImageHash`. `bits` has 2 dimensions, the rows
        and the columns, and the type `bool` or `uint8` with the values 0
        and 1."""
        try:
            view = memoryview(bits)
        except TypeError:
            raise TypeError(
                f"bits must be an array of bits, for example a NumPy array, not {type(bits).__name__}"
            ) from None
        try:
            if view.ndim != 2:
                raise ValueError(
                    f"bits must have 2 dimensions, the rows and the columns, not {view.ndim}"
                )
            if _item_format(view) not in ("?", "B"):
                raise TypeError(
                    f"bits must be an array of bool or uint8, not an array with the buffer format '{view.format}'"
                )
            rows, columns = view.shape  # type: ignore[misc]
            data = view.tobytes()
        finally:
            view.release()
        if rows < 1 or columns < 1:
            raise ValueError(f"bits must have at least 1 row and 1 column, not the shape {(rows, columns)}")
        if data.translate(None, b"\x00\x01"):
            raise ValueError("bits must contain only 0 and 1, or False and True")
        value = int(data.translate(_BIT_DIGITS), 2)
        digits = (rows * columns + 3) // 4
        return ImageHash(f"{value:0{digits}x}", rows=rows, columns=columns, algorithm=algorithm)

    def __array__(self, dtype: Any = None, copy: bool | None = None) -> Any:
        """Returns the bits as a NumPy array with the shape `(rows, columns)`
        and the type `bool`, the same array as `hash` of an imagehash
        `ImageHash`. The array is a new array each time."""
        import numpy

        if copy is False:
            raise ValueError("an ImageHash makes a new array, so it cannot return an array without a copy")
        n = self._rows * self._columns
        value = int(self._hex, 16) & ((1 << n) - 1)
        packed = numpy.frombuffer(value.to_bytes((n + 7) // 8, "big"), dtype=numpy.uint8)
        array = numpy.unpackbits(packed)[-n:].astype(bool).reshape(self._rows, self._columns)
        return array if dtype is None else array.astype(dtype)

    def _to_operand(self) -> tuple[int, int, str, int | None]:
        alg = None if self._algorithm is None else _HASH_ALGORITHM_INDEX[self._algorithm]
        return (self._rows, self._columns, self._hex, alg)

    @property
    def algorithm(self) -> HashAlgorithm | None:
        """The algorithm that made the hash, or `None` when it is unknown."""
        return self._algorithm  # type: ignore[return-value]

    @property
    def rows(self) -> int:
        """The number of rows of the bit matrix."""
        return self._rows

    @property
    def columns(self) -> int:
        """The number of columns of the bit matrix."""
        return self._columns

    @property
    def hex(self) -> str:
        """The hexadecimal form, the same string as `str()` of an imagehash
        `ImageHash`.
        """
        return self._hex

    def distance(self, other: ImageHash | str) -> int:
        """Returns the number of bits that differ from `other`."""
        return _invoke(_OP_HASH_DISTANCE, (self._to_operand(), _hash_operand("other", other)))

    def __sub__(self, other: ImageHash | str) -> int:
        if not isinstance(other, (ImageHash, str)):
            return NotImplemented
        return self.distance(other)

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, ImageHash):
            return NotImplemented
        return (self._rows, self._columns, self._hex) == (other._rows, other._columns, other._hex)

    def __hash__(self) -> int:
        return hash((self._rows, self._columns, self._hex))

    def __str__(self) -> str:
        return self._hex

    def __getnewargs_ex__(self) -> tuple[tuple[str], dict[str, Any]]:
        return (
            (self._hex,),
            {"rows": self._rows, "columns": self._columns, "algorithm": self._algorithm},
        )

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        return (_rebuild_image_hash, (self._hex, self._rows, self._columns, self._algorithm))

    def __repr__(self) -> str:
        alg = "None" if self._algorithm is None else f"'{self._algorithm}'"
        return f"ImageHash('{self._hex}', rows={self._rows}, columns={self._columns}, algorithm={alg})"


def _rebuild_hash_spec(
    algorithm: Any,
    hash_size: int | None,
    high_freq_factor: int | None,
    image_scale: int | None,
    wavelet: Any,
    remove_max_haar_ll: bool | None,
    bin_bits: int | None,
) -> HashSpec:
    return HashSpec(
        algorithm,
        hash_size=hash_size,
        high_freq_factor=high_freq_factor,
        image_scale=image_scale,
        wavelet=wavelet,
        remove_max_haar_ll=remove_max_haar_ll,
        bin_bits=bin_bits,
    )


def _rebuild_image_hash(
    hex: str, rows: int | None, columns: int | None, algorithm: Any
) -> ImageHash:
    return ImageHash(hex, rows=rows, columns=columns, algorithm=algorithm)


def _hash_operand(name: str, value: Any) -> Any:
    if isinstance(value, ImageHash):
        return value._to_operand()
    if isinstance(value, str):
        return value
    raise TypeError(f"{name} must be an ImageHash or a str, not {type(value).__name__}")


def hash_image(
    image: Any,
    *,
    algorithm: HashAlgorithm | None = None,
    hash_size: int | None = None,
    high_freq_factor: int | None = None,
    image_scale: int | None = None,
    wavelet: HashWavelet | None = None,
    remove_max_haar_ll: bool | None = None,
    bin_bits: int | None = None,
    hashes: Sequence[HashSpec] | None = None,
    decode: DecodeOptions | None = None,
) -> ImageHash | list[ImageHash]:
    """Computes the perceptual hash of an image with the algorithm of
    imagehash, or several hashes with `hashes`.

    The input is a `RawImage`, an array of pixels, or an encoded file.
    """
    single_options = (
        hash_size is not None
        or high_freq_factor is not None
        or image_scale is not None
        or wavelet is not None
        or remove_max_haar_ll is not None
        or bin_bits is not None
    )
    if algorithm is not None and hashes is not None:
        raise ValueError("give algorithm or hashes, not both")
    if algorithm is None and hashes is not None:
        if single_options:
            raise ValueError("with hashes, give the options of each hash in its HashSpec")
        if isinstance(hashes, (str, HashSpec)):
            raise TypeError("hashes must be a sequence of HashSpec")
        specs: list[tuple[Any, ...]] = []
        for item in hashes:
            if not isinstance(item, HashSpec):
                raise TypeError(f"each item of hashes must be a HashSpec, not {type(item).__name__}")
            specs.append(item._to_native())
        specs_tuple = tuple(specs)
    elif algorithm is None:
        raise ValueError("give algorithm or hashes")
    else:
        specs_tuple = (
            _build_hash_spec(
                algorithm,
                hash_size,
                high_freq_factor,
                image_scale,
                wavelet,
                remove_max_haar_ll,
                bin_bits,
            ),
        )
    dec_opts = _check_decode_options(decode)
    results = _invoke(_OP_HASH_IMAGE, (_input_native(image), specs_tuple, dec_opts))
    if hashes is None:
        return ImageHash._from_native(results[0])
    return [ImageHash._from_native(item) for item in results]


def hash_distance(a: ImageHash | str, b: ImageHash | str) -> int:
    """Returns the number of bits that differ between two hashes. Each hash is
    an `ImageHash` or its hexadecimal form.
    """
    return _invoke(_OP_HASH_DISTANCE, (_hash_operand("a", a), _hash_operand("b", b)))
