#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.14"
# dependencies = ["cyclopts>=4.3,<5"]
# ///

"""Attach Verus specifications to the production width kernel.

The generated proof file contains the executable bodies of ``src/width.rs``
verbatim. Signatures gain specifications and the two kernel data types gain
public fields so specifications can name their contents; no executable
statement changes. The renderer fails
closed if a signature it must annotate is missing or appears more than once,
so a production edit cannot silently leave verification disconnected from the
code Cargo runs. Generated output belongs under ``target/width-verification``
and is rewritten on every proof run.
"""

from __future__ import annotations

from pathlib import Path

from cyclopts import App

app = App(name="render-width-proof", help=__doc__)
DEFAULT_REPO_ROOT = Path(__file__).resolve().parent.parent

SIGNATURE_MARKER = "#[cfg(test)]"

SPEC_NEW_PIXELS = """    pub const fn new(value: u32) -> (result: Option<Self>)
        ensures
            match result {
                Some(pixels) => value <= MAX_CSS_PIXELS && pixels.spec_value() == value,
                None => value > MAX_CSS_PIXELS,
            },
    {"""

SPEC_NEW_RANGE = """    pub const fn new(lower: CssPixels, upper: CssPixels) -> (result: Option<Self>)
        ensures
            match result {
                Some(range) => lower.spec_value() <= upper.spec_value()
                    && range.spec_lower() == lower.spec_value()
                    && range.spec_upper() == upper.spec_value(),
                None => lower.0 > upper.0,
            },
    {"""

SPEC_CLASSIFY = """    pub const fn classify(self, measured: CssPixels) -> (verdict: WidthVerdict)
        ensures
            match verdict {
                WidthVerdict::BelowLower { deficit } =>
                    measured.spec_value() < self.spec_lower()
                    && (deficit as int) == (self.spec_lower() as int) - (measured.spec_value() as int),
                WidthVerdict::Inside =>
                    // The production verdict refines the model's independent
                    // inclusive predicate, so the two cannot drift.
                    inclusive_upper_holds(self.spec_lower(), self.spec_upper(), measured.spec_value())
                    && self.spec_lower() <= measured.spec_value()
                    && measured.spec_value() <= self.spec_upper(),
                WidthVerdict::AboveUpper { excess } =>
                    measured.spec_value() > self.spec_upper()
                    && (excess as int) == (measured.spec_value() as int) - (self.spec_upper() as int),
            },
            // The Inside verdict is equivalent to the model predicate, so the
            // shipped classifier and the independent interval model cannot
            // drift apart.
            matches!(verdict, WidthVerdict::Inside)
                <==> inclusive_upper_holds(
                    self.spec_lower(), self.spec_upper(), measured.spec_value(),
                ),
    {"""

REPLACEMENTS = [
    (
        "    pub const fn get(self) -> u32 { self.0 }",
        """    pub const fn get(self) -> (value: u32)
        ensures
            value == self.spec_value(),
    { self.0 }""",
    ),
    ("pub struct CssPixels(u32);", "pub struct CssPixels(pub u32);"),
    (
        "pub struct WidthRange {\n    lower: CssPixels,\n    upper: CssPixels,\n}",
        "pub struct WidthRange {\n    pub lower: CssPixels,\n    pub upper: CssPixels,\n}",
    ),
    ("    pub const fn new(value: u32) -> Option<Self> {", SPEC_NEW_PIXELS),
    (
        "    pub const fn new(lower: CssPixels, upper: CssPixels) -> Option<Self> {",
        SPEC_NEW_RANGE,
    ),
    (
        "    pub const fn classify(self, measured: CssPixels) -> WidthVerdict {",
        SPEC_CLASSIFY,
    ),
]

SPEC_IMPLS = """
// The View implementations expose the private fields to specifications
// without making them constructible outside the module.
impl View for CssPixels {
    type V = u32;

    open spec fn view(&self) -> u32 { self.0 }
}

impl View for WidthRange {
    type V = (u32, u32);

    open spec fn view(&self) -> (u32, u32) { (self.lower.0, self.upper.0) }
}

impl CssPixels {
    pub open spec fn spec_value(self) -> u32 { self@ }
}

impl WidthRange {
    pub open spec fn spec_lower(self) -> u32 { self@.0 }

    pub open spec fn spec_upper(self) -> u32 { self@.1 }
}

"""

HEADER = """//! Generated Verus obligations for the production width kernel.
//!
//! Do not edit. `scripts/render_width_proof.py` rewrites this file from
//! `src/width.rs` and `verification/width_obligations.vrs`; the executable
//! function bodies below appear verbatim from the production module.

use vstd::prelude::*;

verus! {

"""

FOOTER = """
} // verus!
"""


def production_half(source: str) -> str:
    """Return the non-test half of the production module.

    Parameters
    ----------
    source : str
        Complete ``src/width.rs`` text.

    Returns
    -------
    str
        Text before the module's single ``#[cfg(test)]`` boundary.

    Raises
    ------
    ValueError
        If the boundary is absent or ambiguous.
    """
    if source.count(SIGNATURE_MARKER) != 1:
        msg = "src/width.rs must have exactly one #[cfg(test)] boundary"
        raise ValueError(msg)
    production = source.split(SIGNATURE_MARKER, 1)[0]
    # The generated file carries its own module documentation, so the
    # production module's leading `//!` block would become an invalid inner
    # attribute after the generated imports.
    lines = production.splitlines()
    while lines and lines[0].startswith("//!"):
        lines.pop(0)
    return "\n".join(lines).lstrip("\n")


def attach_specs(production: str) -> str:
    """Attach specifications to the three executable kernel signatures.

    Parameters
    ----------
    production : str
        The production half of ``src/width.rs``.

    Returns
    -------
    str
        Production text with proof annotations and unchanged bodies.

    Raises
    ------
    ValueError
        If a required signature is missing or duplicated.
    """
    rendered = production
    for signature, replacement in REPLACEMENTS:
        count = rendered.count(signature)
        if count != 1:
            msg = f"expected exactly one occurrence of {signature!r}, found {count}"
            raise ValueError(msg)
        rendered = rendered.replace(signature, replacement, 1)
    return rendered


def render(repo_root: Path) -> Path:
    """Render the proof file and return its path.

    Parameters
    ----------
    repo_root : Path
        Repository root containing ``src`` and ``verification``.

    Returns
    -------
    Path
        The generated proof file under ``target/width-verification``.
    """
    source = (repo_root / "src/width.rs").read_text(encoding="utf-8")
    obligations = (repo_root / "verification/width_obligations.vrs").read_text(
        encoding="utf-8"
    )
    production = attach_specs(production_half(source))
    output = HEADER + production + SPEC_IMPLS + obligations + FOOTER
    destination = repo_root / "target/width-verification/width.rs"
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_text(output, encoding="utf-8")
    return destination


@app.default
def main(
    *,
    repo_root: Path = DEFAULT_REPO_ROOT,
) -> None:
    """Render the proof file from the repository root.

    Parameters
    ----------
    repo_root : Path
        Repository root containing ``src`` and ``verification``; defaults to
        the script's parent repository.
    """
    destination = render(repo_root.resolve())
    print(destination)


if __name__ == "__main__":
    app()
