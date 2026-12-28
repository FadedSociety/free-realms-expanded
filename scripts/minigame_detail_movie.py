"""Build private custom/MinigameDetail.gfx from the original Windows movie.

    python -I minigame_detail_movie.py <original.gfx> <client>/custom/MinigameDetail.gfx
"""
import hashlib
from pathlib import Path
import sys
import zlib


# Windows manifest CRC 2110930616.
SOURCE = "b437bb8a984f1988aee6121a0ec4956d8e8f1878f960280b3742f9e793e81cc2"


def build(source: Path, output: Path) -> None:
    movie = source.read_bytes()
    if hashlib.sha256(movie).hexdigest() != SOURCE:
        raise ValueError("Expected the original Windows MinigameDetail movie")
    body = zlib.decompress(movie[8:])
    # HorzItemScroller.setItemsGroup already hides empty slots, but calls
    # setItemData(undefined) anyway, asking ImageLoader for img://undefined.
    # Reuse the object already read for _visible. Of four AVM1 registers,
    # r1 = this, r2 = slot, r3 = itemsGroup; r0 is free. Eliminating the
    # second array lookup pays for the branch without moving any targets.
    visible = bytes.fromhex("960100 03 49 12 4f")
    lookup = bytes.fromhex("960400 0401 0802 4e 960400 0401 0834 4e 4e")
    call = bytes.fromhex("0701000000 0403 0814 0402 47 4e 960200 083a 52 17")
    original = visible + lookup + bytes.fromhex("960b00") + call
    # StoreRegister preserves the object on the stack for the visibility
    # test. Skip the whole call on an empty slot; both paths advance normally.
    bind = bytes.fromhex("960d00 0400") + call
    guard = bytes.fromhex("960200 0400 12 9d0200") + len(bind).to_bytes(2, "little")
    guarded = bytes.fromhex("870100 00") + visible + guard + bind
    if len(guarded) != len(original) or body.count(original) != 1:
        raise ValueError("Unexpected carousel action sequence")
    body = body.replace(original, guarded, 1)
    with output.open("xb") as dest:
        dest.write(movie[:8])
        dest.write(zlib.compress(body, 9))


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
