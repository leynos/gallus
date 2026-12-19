Feature: Check one real page's width
  The admitted width profile binds one compiled contract to one scenario and
  one viewport. Injected observations let the behavioural scenarios state the
  result algebra without a browser.

  Scenario: The control page passes the inclusive range
    Given a contract that requires a width from 240 to 720 pixels
    And a displayed browser observation of a 720 pixel checkout
    When the width check runs
    Then the result passes with measured width 720 pixels

  Scenario: The seeded page fails one pixel above the range
    Given a contract that requires a width from 240 to 720 pixels
    And a displayed browser observation of a 721 pixel checkout
    When the width check runs
    Then the result fails with reason "above_upper" and distance 1

  Scenario: A driver failure cannot pass
    Given a contract that requires a width from 240 to 720 pixels
    And a measurement transport failure
    When the width check runs
    Then the result is an error and cannot pass
