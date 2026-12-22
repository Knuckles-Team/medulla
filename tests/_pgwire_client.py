"""One statement over the SQL listener of an engine under test."""

from __future__ import annotations

import base64
import hashlib
import hmac
import os
import socket
import struct


def _sha(key: bytes, text: bytes) -> bytes:
    return hmac.new(key, text, hashlib.sha256).digest()


def _send(link: socket.socket, kind: bytes, body: bytes) -> None:
    link.sendall(kind + struct.pack(">I", len(body) + 4) + body)


def _receive(link: socket.socket) -> tuple[bytes, bytes]:
    def exactly(size: int) -> bytes:
        data = b""
        while len(data) < size:
            part = link.recv(size - len(data))
            if not part:
                raise ConnectionError("the SQL listener closed the connection")
            data += part
        return data

    kind = exactly(1)
    body = exactly(struct.unpack(">I", exactly(4))[0] - 4)
    if kind == b"E":
        raise RuntimeError(body.replace(b"\0", b" ").decode(errors="replace"))
    return kind, body


def _sign_in(link: socket.socket, secret: str, user: str) -> None:
    fields = b"user\0" + user.encode() + b"\0database\0__commons__\0\0"
    link.sendall(struct.pack(">II", len(fields) + 8, 196608) + fields)
    _receive(link)
    nonce = base64.b64encode(os.urandom(18)).decode()
    first = f"n=,r={nonce}"
    opening = f"n,,{first}".encode()
    _send(link, b"p", b"SCRAM-SHA-256\0" + struct.pack(">I", len(opening)) + opening)
    server = _receive(link)[1][4:].decode()
    said = dict(part.split("=", 1) for part in server.split(","))
    password = _sha(secret.encode(), b"pgwire:" + user.encode()).hex()
    salted = hashlib.pbkdf2_hmac(
        "sha256", password.encode(), base64.b64decode(said["s"]), int(said["i"])
    )
    last = f"c=biws,r={said['r']}"
    key = _sha(salted, b"Client Key")
    signed = _sha(hashlib.sha256(key).digest(), f"{first},{server},{last}".encode())
    proof = base64.b64encode(bytes(a ^ b for a, b in zip(key, signed, strict=True)))
    _send(link, b"p", f"{last},p={proof.decode()}".encode())


def run_sql(
    port: int, secret: str, user: str, statement: str
) -> list[list[str | None]]:
    """The rows of `statement` as text, on a connection of its own."""

    rows: list[list[str | None]] = []
    with socket.create_connection(("127.0.0.1", port), timeout=30) as link:
        _sign_in(link, secret, user)
        while _receive(link)[0] != b"Z":
            pass
        _send(link, b"Q", statement.encode() + b"\0")
        while True:
            kind, body = _receive(link)
            if kind == b"Z":
                return rows
            if kind != b"D":
                continue
            row, at = [], 2
            for _ in range(struct.unpack(">H", body[:2])[0]):
                size = struct.unpack(">i", body[at : at + 4])[0]
                at += 4
                row.append(None if size < 0 else body[at : at + size].decode())
                at += max(size, 0)
            rows.append(row)
