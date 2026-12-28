"""Build a private custom/game_artifact.gfx from the player's original movie.

    python -I artifact_movie.py <original.gfx> <client>/custom/game_artifact.gfx

The client no longer exports Ui.PlaySound. SoeSoundFreeRealms already uses
PlaySoundEmitter for numeric registrations, as it does for every chain.
Use existing ObjectiveComplete and Quest_Failed effects for the missing WAVs.
"""
import hashlib
from pathlib import Path
import sys
import zlib


# Windows manifest CRC 2784307714. The console export has the same sound
# constants but names unavailable textures, turning every piece white.
SOURCE = "f9f6e3d1959c8c13327e3a14b54d80064f6cd2df0b52a06fb4253c8fb9d95218"


def build(source: Path, output: Path) -> None:
    movie = source.read_bytes()
    if hashlib.sha256(movie).hexdigest() != SOURCE:
        raise SystemExit("Expected the original Windows Artifact Hunt movie")
    body = zlib.decompress(movie[8:])
    # Keep each constant-pool entry the same width, including its terminator.
    # ActionScript's Number() reads the decimal IDs before emitter dispatch.
    for path, effect in ((b"artifact_WinRound.wav", b"15384"), (b"artifact_FailedRound.wav", b"11955")):
        body = body.replace(path, effect.zfill(len(path)))
    with output.open("xb") as dest:
        dest.write(movie[:8])
        dest.write(zlib.compress(body, 9))


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
