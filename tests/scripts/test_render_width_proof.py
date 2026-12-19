"""Unit tests for the proof-rendering boundary checks."""

from __future__ import annotations

import pytest

from render_width_proof import (
    DEFAULT_REPO_ROOT,
    REPLACEMENTS,
    attach_specs,
    production_half,
)

MARKER = "#[cfg(test)]"


def test_production_half_strips_module_docs_and_returns_production() -> None:
    source = "//! docs\npub const X: u32 = 1;\n#[cfg(test)]\nmod tests {}\n"
    assert production_half(source) == "pub const X: u32 = 1;", (
        "the production half must drop module docs and tests"
    )


@pytest.mark.parametrize(
    "source",
    [
        "pub const X: u32 = 1;\n",
        f"#[cfg(test)]\nmod one {{}}\n{MARKER}\nmod two {{}}\n",
    ],
)
def test_production_half_rejects_a_missing_or_duplicated_boundary(source: str) -> None:
    with pytest.raises(ValueError, match="exactly one"):
        production_half(source)


def test_attach_specs_rejects_a_missing_signature() -> None:
    with pytest.raises(ValueError, match="expected exactly one"):
        attach_specs("")


def test_attach_specs_rejects_a_duplicated_signature() -> None:
    signature = REPLACEMENTS[0][0]
    with pytest.raises(ValueError, match="found 2"):
        attach_specs(f"{signature}\n{signature}\n")


def test_attach_specs_renders_the_production_kernel() -> None:
    source = (DEFAULT_REPO_ROOT / "src/width.rs").read_text(encoding="utf-8")
    rendered = attach_specs(production_half(source))
    assert "ensures" in rendered, "the rendered kernel must include its proof clauses"
    assert "pub struct CssPixels(pub u32);" in rendered, (
        "the rendered kernel must include the CssPixels declaration"
    )
