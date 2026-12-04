"""Write the structured and visual reader fixtures (R920.7, R922.6).

Run from the repository root: `python3 tests/fixtures/readers/make_structured.py`.
The output is byte-for-byte reproducible: fixed zip timestamps, no clock reads.
Each test records the SHA-256 of the files it reads.
"""

import hashlib
import json
import struct
import zlib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent
DERIVED = HERE.parent / "derived"

REGIONS = ("north", "south", "east", "west")
ROWS = [(REGIONS[i % 4], f"Q{i % 4 + 1}", str(100 + i)) for i in range(120)]
ITEMS = [(i % 3, f"Item {i + 1}") for i in range(12)]
CAPTION_TABLE = "Table 1: Quarterly totals"
CAPTION_FIGURE = "Figure 1: Growth"

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
WP = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
PIC = "http://schemas.openxmlformats.org/drawingml/2006/picture"


def png() -> bytes:
    """A 1x1 grey PNG."""

    def chunk(tag: bytes, data: bytes) -> bytes:
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", 1, 1, 8, 0, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(b"\x00\x80"))
        + chunk(b"IEND", b"")
    )


def zip_bytes(parts: dict[str, bytes]) -> bytes:
    import io

    out = io.BytesIO()
    with ZipFile(out, "w", ZIP_DEFLATED) as archive:
        for name, data in parts.items():
            info = ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
            info.compress_type = ZIP_DEFLATED
            archive.writestr(info, data)
    return out.getvalue()


def esc(text: str) -> str:
    return text.replace("&", "&amp;").replace("<", "&lt;")


def paragraph(text: str, style: str | None = None, level: int | None = None) -> str:
    props = ""
    if style:
        props += f'<w:pStyle w:val="{style}"/>'
    if level is not None:
        props += f'<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="1"/></w:numPr>'
    props = f"<w:pPr>{props}</w:pPr>" if props else ""
    return f"<w:p>{props}<w:r><w:t>{esc(text)}</w:t></w:r></w:p>"


def drawing() -> str:
    return (
        "<w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData>"
        '<pic:pic><pic:blipFill><a:blip r:embed="rId1"/></pic:blipFill></pic:pic>'
        "</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )


def docx(body: str) -> bytes:
    document = (
        f'<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" '
        f'xmlns:r="{R}" xmlns:a="{A}" xmlns:wp="{WP}" xmlns:pic="{PIC}">'
        f"<w:body>{body}</w:body></w:document>"
    )
    rels = (
        '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns='
        '"http://schemas.openxmlformats.org/package/2006/relationships">'
        f'<Relationship Id="rId1" Type="{R}/image" Target="media/image1.png"/>'
        "</Relationships>"
    )
    content_types = (
        '<?xml version="1.0" encoding="UTF-8"?><Types xmlns='
        '"http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" '
        'ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Default Extension="png" ContentType="image/png"/>'
        '<Override PartName="/word/document.xml" '
        'ContentType="application/vnd.openxmlformats-'
        'officedocument.wordprocessingml.document.main+xml"/></Types>'
    )
    return zip_bytes(
        {
            "[Content_Types].xml": content_types.encode(),
            "word/document.xml": document.encode(),
            "word/_rels/document.xml.rels": rels.encode(),
            "word/media/image1.png": png(),
        }
    )


def structured_docx() -> bytes:
    body = paragraph("Results", "Heading1")
    body += paragraph("The quarter closed above plan.")
    body += "".join(paragraph(text, "ListParagraph", depth) for depth, text in ITEMS)
    header = (
        "<w:tr><w:trPr><w:tblHeader/></w:trPr>"
        + "".join(
            f"<w:tc>{paragraph(cell)}</w:tc>"
            for cell in ("region", "quarter", "amount")
        )
        + "</w:tr>"
    )
    rows = "".join(
        "<w:tr>"
        + "".join(f"<w:tc>{paragraph(cell)}</w:tc>" for cell in row)
        + "</w:tr>"
        for row in ROWS
    )
    body += f"<w:tbl>{header}{rows}</w:tbl>"
    body += paragraph(CAPTION_TABLE, "Caption")
    body += drawing()
    body += paragraph(CAPTION_FIGURE, "Caption")
    return docx(body)


def figure_docx() -> bytes:
    body = paragraph("The chart shows the trend.") + drawing()
    body += paragraph(CAPTION_FIGURE, "Caption")
    return docx(body)


def structured_html() -> bytes:
    # Three levels: nest by depth.
    lists, stack = "", 0
    for depth, text in ITEMS:
        while stack < depth + 1:
            lists += "<ul>"
            stack += 1
        while stack > depth + 1:
            lists += "</ul>"
            stack -= 1
        lists += f"<li>{text}</li>"
    lists += "</ul>" * stack
    head = "<thead><tr><th>region</th><th>quarter</th><th>amount</th></tr></thead>"
    rows = "".join(
        "<tr>" + "".join(f"<td>{cell}</td>" for cell in row) + "</tr>" for row in ROWS
    )
    html = (
        "<!doctype html><html><head><title>Results</title></head><body>"
        "<h1>Results</h1><p>The quarter closed above plan.</p>"
        f"{lists}"
        f"<table><caption>{CAPTION_TABLE}</caption>{head}<tbody>{rows}</tbody></table>"
        '<figure><img src="growth.png" alt="Growth chart"/>'
        f"<figcaption>{CAPTION_FIGURE}</figcaption></figure></body></html>"
    )
    return (html + "\n").encode()


def structured_md() -> bytes:
    lines = ["# Results", "", "The quarter closed above plan.", ""]
    for depth, text in ITEMS:
        lines.append("  " * depth + f"- {text}")
    lines += ["", "| region | quarter | amount |", "|---|---|---|"]
    lines += [f"| {a} | {b} | {c} |" for a, b, c in ROWS]
    lines += [
        "",
        CAPTION_TABLE,
        "",
        "![Growth chart](growth.png)",
        "",
        CAPTION_FIGURE,
        "",
    ]
    return "\n".join(lines).encode()


def scanned_pdf() -> bytes:
    """One page, one image XObject, no text."""
    image = bytes([0x80])
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R "
        b"/Resources << /XObject << /Im0 5 0 R >> >> >>",
    ]
    content = b"q 200 0 0 200 0 0 cm /Im0 Do Q"
    out = bytearray(b"%PDF-1.4\n")
    offsets = []

    def add(number: int, body: bytes) -> None:
        offsets.append(len(out))
        out.extend(f"{number} 0 obj\n".encode() + body + b"\nendobj\n")

    for number, body in enumerate(objects, start=1):
        add(number, body)
    add(4, b"<< /Length %d >>\nstream\n" % len(content) + content + b"\nendstream")
    add(
        5,
        b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray "
        b"/BitsPerComponent 8 /Length 1 >>\nstream\n" + image + b"\nendstream",
    )
    start = len(out)
    out.extend(f"xref\n0 {len(offsets) + 1}\n".encode())
    out.extend(b"0000000000 65535 f \n")
    for offset in offsets:
        out.extend(f"{offset:010d} 00000 n \n".encode())
    out.extend(
        f"trailer\n<< /Size {len(offsets) + 1} /Root 1 0 R >>\n"
        f"startxref\n{start}\n%%EOF\n".encode()
    )
    return bytes(out)


def derived_batches(scanned: bytes, figure: bytes) -> list[dict]:
    """The recorded worker output: one OCR item for the scanned page and one vision
    item for the figure. The test fills in the engine-assigned `document_id`."""

    def unit(blob: bytes, page: int, ordinal: int) -> str:
        return f"{hashlib.sha256(blob).hexdigest()[:16]}:{page}:{ordinal}"

    model = {
        "model_id": "recorded-ocr",
        "model_revision": "2026-12",
        "prompt_digest": None,
    }
    return [
        {
            "document_id": "<document_id>",
            "file_sha256": hashlib.sha256(scanned).hexdigest(),
            "items": [
                {
                    "unit_id": unit(scanned, 1, 0),
                    "text": "Annual report. Revenue grew twelve percent.",
                    "derivation": "ocr",
                    "model": model,
                    "confidence": 0.93,
                }
            ],
        },
        {
            "document_id": "<document_id>",
            "file_sha256": hashlib.sha256(figure).hexdigest(),
            "items": [
                {
                    "unit_id": unit(figure, 0, 0),
                    "text": "A line chart rising from left to right.",
                    "derivation": "vision_description",
                    "model": {**model, "model_id": "recorded-vision"},
                    "confidence": 0.88,
                }
            ],
        },
    ]


def main() -> None:
    files = {
        "structured.docx": structured_docx(),
        "structured.html": structured_html(),
        "structured.md": structured_md(),
        "scanned.pdf": scanned_pdf(),
        "figure.docx": figure_docx(),
    }
    for name, data in files.items():
        (HERE / name).write_bytes(data)
        print(name, hashlib.sha256(data).hexdigest())
    batches = derived_batches(files["scanned.pdf"], files["figure.docx"])
    for name, batch in zip(
        ("derived_scanned.json", "derived_figure.json"), batches, strict=True
    ):
        (DERIVED / name).write_text(json.dumps(batch, indent=2) + "\n")


if __name__ == "__main__":
    main()
