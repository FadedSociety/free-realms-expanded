"""Build private custom/scoreScreen.gfx from the player's Windows movie.

    python -I derby_score_movie.py <original.gfx> <client>/custom/scoreScreen.gfx
"""
import hashlib
from pathlib import Path
import struct
import sys
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parent))
from minigame_start_movie import guard_tint


# Windows manifest CRC 2990280049. The native derby results processor ranks
# equal points by damage dealt minus damage taken. Other screens show gross
# damage and must keep their original translation of DamageDealt (401585).
SOURCE = "b26be1b239b0a35253e6b27da6fc9b2ff9eb07f3e1b2675ea98fb34256efdc8c"
HEADINGS = (
    ("Damage Dealt", "Net Damage"),
    ("Verursachter Schaden", "Nettoschaden"),
    ("Daño infligido", "Daño neto"),
    ("Dégâts provoqués", "Dégâts nets"),
)


def push(*values: str) -> bytes:
    strings = b"".join(b"\0" + value.encode("utf-8") + b"\0" for value in values)
    return struct.pack("<BH", 0x96, len(strings)) + strings


def build(source: Path, output: Path) -> None:
    movie = source.read_bytes()
    if hashlib.sha256(movie).hexdigest() != SOURCE:
        raise ValueError("Expected the original Windows scoreScreen movie")
    length = struct.unpack_from("<I", movie, 4)[0]
    body = bytearray(zlib.decompress(movie[8:])[:length - 8])
    # The same frame renders the post-spin Coins row (plain image set 4809).
    guard_tint(body, 34826, 56)
    package = b"__Packages.scorescreen.display.DerbyListHeading\0"
    tag = body.index(package) + len(package)
    end = tag + 6 + struct.unpack_from("<I", body, tag + 2)[0]
    skip = body.index(bytes.fromhex("9d02005603"), tag, end)
    callback = b"\x9b\x14\0\0\x02\0text\0textField\0"
    size = body.index(callback, tag, end) + len(callback)
    if body[tag:tag + 2] != b"\xff\x0e" or skip + 5 + 0x356 != end - 2 or body[size:size + 2] != b"\x1f\0":
        raise ValueError("Unexpected DerbyListHeading action layout")

    # In setString(text, textField), translate only a matching heading. Keep
    # the original width-fitting call and any unknown locale text intact.
    prefix = bytearray()
    for heading, net in HEADINGS:
        assign = push("text", net) + b"\x1d"  # SetVariable
        prefix += push("text") + b"\x1c" + push(heading)  # GetVariable, literal
        prefix += b"\x13\x12\x9d\x02\0" + struct.pack("<h", len(assign))  # StringEquals, Not, If
        prefix += assign
    struct.pack_into("<H", body, size, 31 + len(prefix))
    struct.pack_into("<h", body, skip + 3, 0x356 + len(prefix))
    struct.pack_into("<I", body, tag + 2, end - tag - 6 + len(prefix))
    body[size + 2:size + 2] = prefix
    with output.open("xb") as dest:
        dest.write(movie[:4])
        dest.write(struct.pack("<I", len(body) + 8))
        dest.write(zlib.compress(body, 9))


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
