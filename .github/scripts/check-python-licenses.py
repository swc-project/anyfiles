"""Check the PEP 639 metadata and license files in built Python packages."""

import sys
import tarfile
import zipfile
from email.parser import BytesHeaderParser
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]


def check(path, metadata, read_license):
    if metadata["License-Expression"] != "Apache-2.0":
        raise ValueError(f"{path}: expected License-Expression: Apache-2.0")
    required = [ROOT / "LICENSE"]
    # The family crate of the package, for example crates/anyfiles_image for
    # anyfiles-image. Its port notices must ship in the package.
    crate = ROOT / "crates" / metadata["Name"].replace("-", "_")
    if not crate.is_dir():
        raise ValueError(f"{path}: no family crate {crate} for {metadata['Name']}")
    notices = crate / "THIRD_PARTY_NOTICES.md"
    if notices.exists():
        required.append(notices)
    # The licenses of the Rust crates in the extension module, from the
    # binding directory, for example bindings/python/image for anyfiles-image.
    family = metadata["Name"].removeprefix("anyfiles-")
    required.append(ROOT / "bindings/python" / family / "THIRD_PARTY_LICENSES.md")
    for source in required:
        if source.name not in metadata.get_all("License-File", []):
            raise ValueError(f"{path}: missing License-File: {source.name}")
        if not source.exists():
            raise ValueError(f"{path}: {source} does not exist")
        if read_license(source.name) != source.read_bytes():
            raise ValueError(f"{path}: packaged {source.name} differs from {source}")


def check_distribution(path):
    if path.suffix == ".whl":
        name, version, *_ = path.name.split("-")
        info = f"{name}-{version}.dist-info"
        with zipfile.ZipFile(path) as wheel:
            metadata = BytesHeaderParser().parsebytes(wheel.read(f"{info}/METADATA"))
            check(path, metadata, lambda name: wheel.read(f"{info}/licenses/{name}"))
    else:
        root = path.name.removesuffix(".tar.gz")
        with tarfile.open(path) as sdist:
            def read(name):
                with sdist.extractfile(f"{root}/{name}") as member:
                    return member.read()

            check(path, BytesHeaderParser().parsebytes(read("PKG-INFO")), read)


if __name__ == "__main__":
    for arg in sys.argv[1:]:
        check_distribution(Path(arg))
