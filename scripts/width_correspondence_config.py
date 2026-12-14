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
    """Returns the SHA-256 of a text."""
    return hashlib.sha256(text.encode()).hexdigest()


def file_sha256(path: Path) -> str:
    """Returns the SHA-256 of a file."""
    return hashlib.sha256(path.read_bytes()).hexdigest()


def fixture_hashes() -> dict[str, str]:
    """Returns the committed fixture hashes by variant."""
    manifest = json.loads((FIXTURES / "manifest.json").read_text(encoding="utf-8"))
    return {
        name: file_sha256(FIXTURES / entry["path"])
        for name, entry in manifest["fixtures"].items()
        if name in VARIANTS
    }
