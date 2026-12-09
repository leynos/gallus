# Corpus provenance

Every case in this corpus states its origin. Original cases are synthetic and
ISC-licensed. Upstream-derived cases are listed below with the repository,
commit, path, and the changes made. The upstream material is Apache-2.0; the
verbatim licence is `LICENSE-APACHE-2.0`.

Upstream repository: <https://github.com/galenframework/galen> Upstream commit:
`6c7dc1f11d097e6aa49c45d6a77ee688741657a4`

| Case identifier               | Upstream path                                                                        | Changes made                                                                                                                                        |
| ----------------------------- | ------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `dim-upstream-width-exact`    | `galen-core/src/test/java/com/galenframework/tests/speclang2/SpecsReaderV2Test.java` | Extracted the source string literal `width 10px`; the observation and record are this repository's.                                                 |
| `dim-upstream-width-between`  | `galen-core/src/test/java/com/galenframework/tests/speclang2/SpecsReaderV2Test.java` | Extracted the source string literal `width 5 to 8px`; the observation and record are this repository's.                                             |
| `dim-upstream-height-exact`   | `galen-core/src/test/java/com/galenframework/tests/speclang2/SpecsReaderV2Test.java` | Extracted the source string literal `height 10px`; the observation and record are this repository's.                                                |
| `dim-upstream-height-between` | `galen-core/src/test/java/com/galenframework/tests/speclang2/SpecsReaderV2Test.java` | Extracted the source string literal `height 5 to 8px`; the observation and record are this repository's.                                            |
| `dim-reject-upstream-extra`   | `galen-core/src/test/java/com/galenframework/tests/speclang2/SpecsReaderV2Test.java` | Extracted the source string literal `width 10 to 40 px 1234 px` (with a trailing space); the expected rejection is this repository's oracle record. |
| `page-upstream-syntax-error`  | `galen-core/src/test/resources/speclang2/syntax-error.gspec`                         | Reproduced verbatim as the page source string; the diagnostic line is this repository's oracle record.                                              |

_Table 1: Upstream-derived corpus cases and their changes._

All other cases are synthetic: written for this repository, ISC-licensed, and
not derived from upstream text. The `galen-core-v1` profile admits only the
forms named in the design; upstream quirks observed while recording are
classified `quirk` and excluded from agreement counts.
