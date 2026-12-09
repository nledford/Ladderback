Feature: A machine that sees two hubs recovered from one Recovery Kit stops maintaining
  Only the holder of a Recovery Kit can sign a recovery with its recovery
  key, so two recoveries signed by one recovery key that hand the hub over
  to two different keys prove the kit was used twice: a forked recovery.
  Each of the two hubs grants leases of its own, so two machines may
  maintain one repository at once (I1). A machine that sees both keeps the
  other recovery in its pin, runs nothing in its repositories but checks,
  and keeps renewing its leases, so its own hub grants them to nobody else.
  When one probe finds both hubs, it follows neither. Only pairing with a
  token from the hub the person keeps, either of the two, ends the pause,
  and a fork a token ended is never raised again (§7.2; §16, decisions
  212, 185 and 137).

  Scenario: A machine that followed one recovery sees another from the same kit
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And it holds the lease on the repository "photos"
    When another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    Then the laptop keeps the other recovery as two hubs recovered from one Recovery Kit
    And it stays with the hub it followed
    And its maintenance of "photos" is paused, saying two hubs were recovered from one Recovery Kit
    And it still renews its lease on "photos", for checks alone

  Scenario: The other recovery is seen at the laptop's own number too
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    When another hub, recovered from the same kit as recovery 3, answers at the laptop's other address
    Then the laptop keeps the other recovery as two hubs recovered from one Recovery Kit

  Scenario: A machine that sees both recoveries at once follows neither
    Given a laptop that holds the recovery key of recovery 2
    When one hub answers with recovery 3 and another with recovery 9, both from that kit
    Then the laptop follows neither and keeps them as two hubs recovered from one Recovery Kit
    And hub-status says "hub-forked"

  Scenario: A later recovery of the same hub isn't two hubs
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    When its hub answers with recoveries 3 and 4
    Then the laptop follows recovery 4, from the recovery key of recovery 3
    And it keeps no two hubs recovered from one Recovery Kit

  Scenario: An old hub that ran on after its recovery isn't two hubs
    Given a laptop that holds the recovery key of recovery 2
    When one address answers with recovery 3 and the other with no recovery, under the old hub key
    Then the laptop follows recovery 3, from the recovery key of recovery 2
    And it keeps no two hubs recovered from one Recovery Kit

  Scenario: A recovery signed by a key the laptop never trusted is refused, not kept
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    When the person gives the laptop the address of a hub recovered from another kit
    Then the laptop refuses that hub's key
    And it keeps no two hubs recovered from one Recovery Kit

  Scenario: A machine paired with a token after a recovery knows the kit it came from
    Given a laptop paired with a token to a hub recovered from the kit of recovery 2, and connected once
    When another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    Then the laptop keeps the other recovery as two hubs recovered from one Recovery Kit

  Scenario: Pairing again with a token to the hub the person keeps ends the pause
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And it holds the lease on the repository "photos"
    And another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    And the other hub is stopped
    When the laptop pairs again with a token from the hub it follows
    Then it keeps no two hubs recovered from one Recovery Kit
    And its maintenance of "photos" is no longer paused for two hubs

  Scenario: A laptop that followed the hub the person stops pairs with the kept hub's token
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And it holds the lease on the repository "photos"
    And another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    When the laptop pairs with a token from the hub recovered as recovery 7
    Then it pins the hub recovered as recovery 7
    And it keeps no two hubs recovered from one Recovery Kit
    And it holds no lease on "photos" from the hub it left

  Scenario Outline: A laptop that followed neither hub pairs with either hub's token
    Given a laptop that holds the recovery key of recovery 2
    And one hub answered with recovery 3 and another with recovery 9, both from that kit
    When the laptop pairs with a token from the hub recovered as recovery <kept>
    Then it pins the hub recovered as recovery <kept>
    And it keeps no two hubs recovered from one Recovery Kit

    Examples:
      | kept |
      | 3    |
      | 9    |

  Scenario: Two hubs a token settled aren't raised again
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And it holds the lease on the repository "photos"
    And another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    And the laptop paired again with a token from the hub it follows
    When the other hub answers again at the laptop's other address
    Then it keeps no two hubs recovered from one Recovery Kit
    And its maintenance of "photos" is no longer paused for two hubs

  Scenario: A laptop that followed neither keeps the other hub once it follows one
    Given a laptop that holds the recovery key of recovery 2
    And one hub answered with recovery 3 and another with recovery 9, both from that kit
    And the other hub is stopped
    When the laptop connects again
    Then the laptop follows recovery 3, from the recovery key of recovery 2
    And it keeps recovery 9 as two hubs recovered from one Recovery Kit

  Scenario: A machine paired with a token after a recovery names the recovery its hub came from
    Given a laptop paired with a token to a hub recovered from the kit of recovery 2, and connected once
    When the person gives the laptop the address of another hub, recovered from the same kit as recovery 7
    Then the laptop says its hub came from recovery 3, and the other from recovery 7
    When the person opens the laptop's pairing
    Then it says two hubs were recovered from one Recovery Kit: the hub it follows, under recovery 3, and the other, under recovery 7

  Scenario: The machine's page names both hubs of a forked recovery
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    When the person opens the laptop's pairing
    Then it says two hubs were recovered from one Recovery Kit: the hub it follows, under recovery 3, and the other, under recovery 7
    And it says when the laptop first saw them

  Scenario: The machine's page says the laptop follows neither of two hubs
    Given a laptop that holds the recovery key of recovery 2
    And one hub answered with recovery 3 and another with recovery 9, both from that kit
    When the person opens the laptop's pairing
    Then it says two hubs were recovered from one Recovery Kit, under recoveries 3 and 9, and that the laptop follows neither

  Scenario: The machine's page names the forked recovery it kept while its hub doesn't answer
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    And its own hub stops answering
    When the person opens the laptop's pairing
    Then it says two hubs were recovered from one Recovery Kit

  Scenario: A token from the hub the person keeps leaves no two hubs on the page
    Given a laptop that followed recovery 3 from the Recovery Kit of recovery 2
    And another hub, recovered from the same kit as recovery 7, answers at the laptop's other address
    When the person opens the laptop's pairing
    Then it says two hubs were recovered from one Recovery Kit
    When the laptop pairs again with a token from the hub it follows
    And the person opens the laptop's pairing
    Then it says nothing of two hubs recovered from one Recovery Kit

  Scenario Outline: A hub recovered again after two hubs were recovered from one Recovery Kit is named by the recovery that forked
    Given a laptop that holds the recovery key of recovery 2
    When one hub answers with recoveries <one> and another with recoveries <another>, both from that kit
    Then the laptop names the two hubs by the hubs recoveries 3 and 9 made
    When the person opens the laptop's pairing
    Then it says two hubs were recovered from one Recovery Kit, under recoveries 3 and 9, and that the laptop follows neither

    # Either hub may be the one the probe heard first, so each is
    # recovered again in turn.
    Examples:
      | one    | another |
      | 3 and 4 | 9      |
      | 3      | 9 and 10 |
