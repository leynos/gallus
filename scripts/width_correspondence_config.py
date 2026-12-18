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
    """Returns the committed fixture hashes for the compared variants.

    Reads the fixture manifest and hashes the bytes on disk, so a changed
    fixture is detected even when the manifest's recorded digest is stale. Only
    variants listed in :data:`VARIANTS` that appear in the manifest are
    returned; variants absent from the manifest are skipped.

    Returns
    -------
    dict[str, str]
        The lowercase hexadecimal SHA-256 digest for each compared variant
        present in the manifest.

    Raises
    ------
    OSError
        When the manifest or a selected fixture file cannot be read, including
        ``FileNotFoundError`` for a missing fixture file.
    UnicodeDecodeError
        When the manifest is not valid UTF-8.
    json.JSONDecodeError
        When the manifest is not valid JSON.
    KeyError
        When the manifest omits the ``fixtures`` mapping or an entry omits
        ``path``.
    """
    manifest = json.loads((FIXTURES / "manifest.json").read_text(encoding="utf-8"))
    return {
        name: file_sha256(FIXTURES / entry["path"])
        for name, entry in manifest["fixtures"].items()
        if name in VARIANTS
    }
