Feature: Galen oracle harness for absolute dimensions and visible
  The harness reports what the pinned Galen build answered, and never
  mistakes its own failures for answers.

  Scenario: The reference evaluator agrees with the recorded oracle answers
    Given the recorded galen-core-v1 seed corpus
    And the reference evaluator
    When every core validation case is compared with its recorded answer
    Then no discrepancy is reported
    And every required partition has at least one eligible case

  Scenario: An exclusive upper bound is exposed at the boundary witnesses
    Given the recorded galen-core-v1 seed corpus
    And an evaluator that treats inclusive upper bounds as exclusive
    When every core validation case is compared with its recorded answer
    Then a semantic discrepancy is reported for exactly the at-upper witnesses
    And one of them is "dim-width-range-720"

  Scenario: A candidate that accepts everything is exposed
    Given the recorded galen-core-v1 seed corpus
    And a candidate that accepts every source
    When every core syntax case is compared with its recorded answer
    Then a rejection discrepancy is reported for exactly the rejected cases

  Scenario: A missing oracle runtime is inconclusive, not a rejection
    Given an oracle installation whose Java program does not exist
    When the harness asks the oracle about "width 240 to 720 px"
    Then the outcome is the harness failure "oracle_unavailable"
    And the comparison is inconclusive

  Scenario: A corpus changed after recording fails the run
    Given a copy of the corpus in which one observation was edited
    When the corpus is loaded
    Then loading fails with a broken-seal error naming that case file