"""Shared constants and hashing for the width correspondence lane."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = """@objects
    checkout css #checkout

= Checkout =
    checkout:
        width 240 to 720 px
"""
FIXTURES = ROOT / "tests/fixtures/width"
CHROME_VERSION = "159.0.8154.6"
MAX_REFERENCE_AGE_SECONDS = 3600
VARIANTS = ("control", "seeded")


def sha256(text: str) -> str:
    """Returns the SHA-256 of a text.

    Parameters
    ----------
    text : str
        Text to hash; it is encoded as UTF-8 first.

    Returns
    -------
    str
        The lowercase hexadecimal digest of the UTF-8 bytes.
    """
    return hashlib.sha256(text.encode()).hexdigest()


def file_sha256(path: Path) -> str:
    """Returns the SHA-256 of a file.

    Parameters
    ----------
    path : Path
        File whose bytes are hashed.

    Returns
    -------
    str
        The lowercase hexadecimal digest of the file's bytes.

    Raises
    ------
    OSError
        When the file cannot be read.
    """
    return hashlib.sha256(path.read_bytes()).hexdigest()


def fixture_hashes() -> dict[str, str]:
    """Returns the committed fixture hashes by variant.

    Reads the fixture manifest and hashes the bytes on disk, so a changed
    fixture is detected even when the manifest's recorded digest is stale.

    Returns
    -------
    dict[str, str]
        One hexadecimal SHA-256 digest per compared variant.

    Raises
    ------
    OSError
        When the manifest or a fixture file cannot be read.
    json.JSONDecodeError
        When the manifest is not valid JSON.
    KeyError
        When the manifest omits the ``fixtures`` mapping, a variant path, or a
        fixture file on disk.
    """
    manifest = json.loads((FIXTURES / "manifest.json").read_text(encoding="utf-8"))
    return {
        name: file_sha256(FIXTURES / entry["path"])
        for name, entry in manifest["fixtures"].items()
        if name in VARIANTS
    }
