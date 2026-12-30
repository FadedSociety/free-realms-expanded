"""Build a private MinigameStartScreen.gfx, LootWheelOfAwesomeness.gfx or ToolTipSystem.gfx.

    python -I minigame_start_movie.py <original.gfx> <client>/custom/<same-name.gfx>
"""
import hashlib
from pathlib import Path
import struct
import sys
import zlib


START_SCREEN = "c9a55a24d21f39871327342fd87d38c54da8363274a2d8dce9b7751fc615f684"

# Original Windows digest -> (frame 1 DoAction offset, constant pool index of "tint").
MOVIES = {
    START_SCREEN: (10530, 56),
    "f30fd882087a1350d540cd1f03974cc110cf6b1f5d738e54838b78357ff8dd80": (8837, 59),
    # ToolTipSystem (Assets_007, entry 5438) loads its own mask on prize hover.
    "224cea8e012e427fe00e6555c568860161bbf6de38642aa64812be4f82313983": (14761, 56),
}


def guard_tint(body: bytearray, tag: int, tint_index: int) -> None:
    """Load the original base slot, but request its mask only for an actual tint."""
    function = body.index(b"\x8e\x45\0frSetTintableIcon\0", tag) + 3
    size = function + 69 - 2
    end = size + 2 + struct.unpack_from("<H", body, size)[0]
    # Only the second load (tintMov, imageSetId, slot + 3). The preceding
    # base image load uses the caller's slot, or Medium when unspecified.
    mask = bytes.fromhex(
        f"960700 0402 0703000000 47 960400 0405 08{tint_index - 1:02x} 1c "
        f"960700 0703000000 08{tint_index - 4:02x} 3d 17"
    )
    start = end - len(mask)
    if body[tag:tag + 2] != b"\x3f\x03" or body[start:end] != mask:
        raise ValueError("Unexpected minigame tint action layout")

    # Store rows serialize no tint as zero or empty text. The movie also
    # hides -1, but used to request a mask before hiding it. Skip that load
    # for both sentinels, leaving real colours and the load listener intact.
    tint = bytes.fromhex(f"960200 08{tint_index:02x} 1c 4a")  # Number(tint)
    guard = tint + b"\x12" + tint + bytes.fromhex("960500 07ffffffff 49 11")
    guard += bytes.fromhex("9d0200") + struct.pack("<h", len(mask))
    struct.pack_into("<H", body, size, end - size - 2 + len(guard))
    tag_size = struct.unpack_from("<I", body, tag + 2)[0]
    struct.pack_into("<I", body, tag + 2, tag_size + len(guard))
    body[start:start] = guard


def position_start_window(body: bytearray) -> None:
    """Bring each new card on-screen even when the stage size hasn't changed."""
    # Lua parks the window above the canvas. The stock initialize() fills the
    # panels but waits for Stage.onResize to slide it in. A second Load at the
    # same resolution can miss that event and leave only the blurred scene.
    tag = 119016  # MinigameStartScreenWindow DoInitAction, before guard_tint
    branch = tag + 1348  # skip the class definition when it already exists
    size = tag + 3915  # initialize(callback) DefineFunction2 code length
    tag_size = struct.unpack_from("<I", body, tag + 2)[0]
    code_size = struct.unpack_from("<H", body, size)[0]
    end = size + 2 + code_size
    if (body[tag:tag + 2] != bytes.fromhex("ff0e")
            or body[branch:branch + 3] != bytes.fromhex("9d0200")
            or body[end - 6:end] != bytes.fromhex("0401 0844 52 17")):
        raise ValueError("Unexpected minigame start window layout")
    # this.onResize(): use the movie's normal easing, centering and callback.
    resize = bytes.fromhex("960900 0700000000 0401 0849 52 17")
    skip = struct.unpack_from("<h", body, branch + 3)[0]
    struct.pack_into("<H", body, size, code_size + len(resize))
    struct.pack_into("<h", body, branch + 3, skip + len(resize))
    struct.pack_into("<I", body, tag + 2, tag_size + len(resize))
    body[end:end] = resize


def bind_start_icon(body: bytearray) -> None:
    """Let MinigameWindowFlyout.setIcon replace sprite 184's three-shield placeholder."""
    # Only change the placement at depth 19. Scale the 128px holder by
    # 1.25 x 1.125 at (111,76), above Switch Jobs. The name shrinks by four bytes.
    body[9121:9140] = bytes.fromhex("c9400048000d45617c00") + b"icon\0"
    struct.pack_into("<I", body, 9112, 20)  # PlaceObject2
    struct.pack_into("<I", body, 8962, 174)  # DefineSprite


def prepare_movie(movie: bytes, *, start_only: bool = False) -> bytes:
    digest = hashlib.sha256(movie).hexdigest()
    if start_only and digest != START_SCREEN:
        raise ValueError("MinigameStartScreen.gfx does not match its pin")
    layout = MOVIES.get(digest)
    if layout is None:
        raise ValueError("Expected an original Windows minigame start, loot wheel or tooltip movie")
    # The packed movies have extra bytes beyond their declared end tags.
    length = struct.unpack_from("<I", movie, 4)[0]
    body = bytearray(zlib.decompress(movie[8:])[:length - 8])
    # Edit from the highest stock offset down. Each change resizes its tag.
    if digest == START_SCREEN:
        position_start_window(body)
    guard_tint(body, *layout)
    if digest == START_SCREEN:
        bind_start_icon(body)
    return movie[:4] + struct.pack("<I", len(body) + 8) + zlib.compress(body, 9)


def build(source: Path, output: Path) -> None:
    prepared = prepare_movie(source.read_bytes())
    with output.open("xb") as dest:
        dest.write(prepared)


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
