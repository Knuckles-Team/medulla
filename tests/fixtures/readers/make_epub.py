"""Write the EPUB fixtures (MEDULLA-INGEST-WORKER-R700.11).

Run from the repository root: `python3 tests/fixtures/readers/make_epub.py`.
The output is byte-for-byte reproducible. Each test records the SHA-256 of the
files it reads.
"""

import hashlib
import io
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent

CONTAINER = (
    '<?xml version="1.0"?><container version="1.0" '
    'xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>'
    '<rootfile full-path="OEBPS/content.opf" '
    'media-type="application/oebps-package+xml"/>'
    "</rootfiles></container>"
)
PACKAGE = (
    '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" '
    'unique-identifier="id"><metadata/><manifest>'
    '<item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>'
    '<item id="c2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>'
    "</manifest><spine>"
    '<itemref idref="c1"/><itemref idref="c2"/></spine></package>'
)
CHAPTER_ONE = (
    '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml">'
    "<head><title>One</title></head><body><h1>Chapter One</h1>"
    "<p>It is a truth.</p><p>A second line.</p></body></html>"
)
CHAPTER_TWO = (
    '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml">'
    "<head><title>Two</title></head><body><h1>Chapter Two</h1>"
    "<p>The end.</p></body></html>"
)
ENCRYPTION = (
    '<?xml version="1.0"?><encryption '
    'xmlns="urn:oasis:names:tc:opendocument:xmlns:container" '
    'xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData>'
    "<enc:EncryptionMethod "
    'Algorithm="http://www.w3.org/2001/04/xmlenc#aes256-cbc"/>'
    "<enc:CipherData>"
    '<enc:CipherReference URI="OEBPS/text/ch2.xhtml"/></enc:CipherData>'
    "</enc:EncryptedData></encryption>"
)


def package(extra: dict[str, str]) -> bytes:
    parts = {
        "META-INF/container.xml": CONTAINER,
        "OEBPS/content.opf": PACKAGE,
        "OEBPS/ch1.xhtml": CHAPTER_ONE,
        "OEBPS/text/ch2.xhtml": CHAPTER_TWO,
        **extra,
    }
    out = io.BytesIO()
    with ZipFile(out, "w") as archive:
        mimetype = ZipInfo("mimetype", date_time=(2026, 1, 1, 0, 0, 0))
        mimetype.compress_type = ZIP_STORED
        archive.writestr(mimetype, "application/epub+zip")
        for name, text in parts.items():
            info = ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = ZIP_DEFLATED
            archive.writestr(info, text)
    return out.getvalue()


def main() -> None:
    files = {
        "sample.epub": package({}),
        "encrypted.epub": package({"META-INF/encryption.xml": ENCRYPTION}),
    }
    for name, data in files.items():
        (HERE / name).write_bytes(data)
        print(name, hashlib.sha256(data).hexdigest())


if __name__ == "__main__":
    main()
