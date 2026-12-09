# `galen-core-v1` seed corpus

This directory is the committed reference for the pinned Galen build. It holds
hand-authored cases with authors' predictions, recorder-written expected
answers, and the manifest that seals both.

The corpus is test data and oracle-written records, not source code. Do not
edit files under `expected/` or the `seal` field in `manifest.json` by hand.
They are written only by `make oracle-record` from the pinned build. If an
author's prediction disagrees with the oracle, correct the prediction or
reclassify the case as a quirk; never weaken the recorded answer.

## Layout

```plaintext
galen-core-v1/
├── LICENSE-APACHE-2.0
├── PROVENANCE.md
├── README.md
├── manifest.json
├── cases/
│   ├── dimension-semantics.json
│   ├── dimension-syntax.json
│   ├── page-structure.json
│   └── visible.json
└── expected/
    └── <same names, written by the recorder>
```

`cases/<name>.json` and `expected/<name>.json` are JSON arrays with matching
file sets; the seal in `manifest.json` covers every file in both directories.

## Format

Two versions are independent. `gallus.oracle-corpus/1` identifies how to read
this directory; `gallus.oracle-protocol/1` identifies how the Java adapter
reads a request and writes a response. A version identifies an interpretation,
not a promise to read older formats.

A case is:

```json
{
  "id": "dim-width-range-720",
  "disposition": "core",
  "tags": ["dimension", "semantics"],
  "origin": {"kind": "synthetic"},
  "licence": "ISC",
  "query": {
    "kind": "validate",
    "spec": "width 240 to 720 px",
    "object": "object",
    "observation": {
      "present": true,
      "displayed": true,
      "area": {"left": 0, "top": 0, "width": 720, "height": 100}
    }
  },
  "prediction": {
    "kind": "validation",
    "witness": "at_upper",
    "structure": {
      "kind": "width",
      "form": "between",
      "unit": "css_px",
      "lower": {"value": "240", "precision": 0, "inclusive": true},
      "upper": {"value": "720", "precision": 0, "inclusive": true}
    }
  }
}
```

- `disposition` is `core` (the profile claim, with a prediction) or `quirk`
  (recorded, reported separately, and excluded from agreement counts).
- `origin` is `{"kind":"synthetic"}` or an `upstream` object naming the
  repository, commit, path, and the changes made.
- `licence` is `ISC` for original cases or `Apache-2.0` for derived ones.
- `query.kind` is `syntax` (with `mode` `line` or `page` and `source`) or
  `validate` (with `spec`, `object`, and `observation`).
- `prediction.kind` is `syntax_accepted` (with a `structure`), `syntax_rejected`
  (with an optional `line`), or `validation` (with a `witness` and `structure`).
- `modelling` is omitted for modelled cases and is `unmodelled` for a semantic
  case the integer reference model cannot evaluate.
- `quarantine` states why a case's recorded answer is a harness failure. Such a
  case is excluded from every count except the quarantined count.

An expected record is:

```json
{
  "id": "dim-width-range-720",
  "query_sha256": "<sha256 of the canonical whole query>",
  "answer": {"kind": "passed"}
}
```

The answer may also be `accepted`, `rejected`, `failed`, or a case failure. The
query digest binds the answer to the whole query, observation included.

## Witness classes

A validation prediction states where its observation sits: `below_lower`,
`at_lower`, `inside`, `at_upper`, `above_upper`, `absent`, or `not_displayed`.
Every inclusive bound has an at-bound and a just-outside witness; the central
width range `width 240 to 720 px` contains all seven classes.

## Adding a case

1. Add the case to the appropriate `cases/<name>.json` array, with an origin,
   a licence, and a prediction written without consulting the oracle.
2. Run `make oracle-build` once on a machine with a JDK of feature release 21
   and Maven, then `make oracle-record` to write `expected/` and a new seal.
3. Run `make test` and `make oracle-verify`.
4. If the prediction and the oracle disagree, record the disagreement in the
   ExecPlan and correct the prediction, or reclassify the case as a quirk with
   a reason. A quirk carries no prediction. Never edit the expected file.
5. Run `make oracle-record`, `make test`, and `make oracle-verify` again after
   changing a prediction or a disposition, so the seal and the recorded answers
   match the case.

## Provenance

Every upstream-derived case is listed in `PROVENANCE.md`. The Apache-2.0
licence text is reproduced verbatim in `LICENSE-APACHE-2.0`. The repository
itself is ISC-licensed.
