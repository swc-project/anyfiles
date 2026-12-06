"""Deterministic test images, the same as `src/palette/test_support.rs`.

The scripts in this directory compute the expected values of the palette
tests with the reference packages. Run them with Python 3.10 or later in a
virtual environment that has the reference package.
"""


def xorshift(seed):
    state = [0x9E3779B9 if seed == 0 else seed & 0xFFFFFFFF]

    def next_value():
        x = state[0]
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        state[0] = x
        return x

    return next_value


def test_image(seed, width, height, kind):
    """Returns `(width, height, data)` with RGBA bytes.

    `kind` is "photo", "alpha", or "few-colors".
    """
    rng = xorshift(seed)
    palette = []
    for _ in range(12):
        v = rng()
        palette.append((v & 255, (v >> 8) & 255, (v >> 16) & 255))
    data = bytearray()
    for y in range(height):
        for x in range(width):
            noise = rng()
            block = (x // 8 + (y // 8) * 7) % 12
            a = 255
            if kind == "few-colors":
                rgb = palette[block]
            else:
                if (x // 8 + y // 8) % 5 == 0:
                    rgb = palette[block]
                else:
                    gx = x * 255 // max(width - 1, 1)
                    gy = y * 255 // max(height - 1, 1)

                    def n(shift):
                        return ((noise >> shift) & 31) - 16

                    def clamp(v):
                        return min(255, max(0, v))

                    rgb = (clamp(gx + n(0)), clamp(gy + n(5)), clamp((gx + gy) // 2 + n(10)))
                if kind == "alpha":
                    band = [0, 64, 128, 200, 255][(x * 5 // max(width, 1)) % 5]
                    a = 255 if ((noise >> 20) & 7) == 0 else band
            data += bytes((rgb[0], rgb[1], rgb[2], a))
    return width, height, bytes(data)


def checksum(image):
    _, _, data = image
    return sum(
        data[i] + 3 * data[i + 1] + 7 * data[i + 2] + 11 * data[i + 3]
        for i in range(0, len(data), 4)
    )


if __name__ == "__main__":
    print(checksum(test_image(1, 16, 16, "alpha")))
