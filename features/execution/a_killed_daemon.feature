Feature: A daemon that dies leaves nothing it started running
  A retention read's rclone runs in a process group of its own, which the
  daemon's orderly stop ends (decision 206), and a hook or a password command
  in one its timeout ends (decision 34). A daemon that dies without that stop (killed, out of
  memory, crashed, its terminal closed) leaves each to a guard of its own,
  which stops its group once the daemon is gone (§16, decision 221).

  @e2e
  Scenario Outline: A daemon that dies by <signal> while a forget preview starts its rclone leaves nothing running
    Given Ladderback is serving on loopback with the plan "home", its repository behind a wrapped rclone that never says where it serves to the daemon
    And the repository holds the declared history "small": 3 snapshots of the plan "home"
    And the daemon's plan keeps the last 1 snapshot
    When the owner has begun previewing forgetting
    And the wrapped rclone's child is running
    And the daemon is sent <signal>, and has ended
    Then no stand-in for rclone is left running
    And nothing the daemon started is left running

    Examples:
      | signal  |
      | SIGKILL |
      | SIGHUP  |

  # A daemon started under nohup ignores a hangup, as the person meant it
  # to: its guards leave what it started running too, since its process
  # never ended.
  @e2e
  Scenario: A daemon started under nohup keeps serving through a hangup, and its forget preview's rclone keeps running
    Given the daemon is started under nohup
    And Ladderback is serving on loopback with the plan "home", its repository behind a wrapped rclone that never says where it serves to the daemon
    And the repository holds the declared history "small": 3 snapshots of the plan "home"
    And the daemon's plan keeps the last 1 snapshot
    When the owner has begun previewing forgetting
    And the wrapped rclone's child is running
    And the daemon is sent a hangup
    Then the daemon has outlived the hangup
    And the wrapped rclone's child is still running

  # A hook gets its timeout's grace to end before it is killed.
  @e2e
  Scenario Outline: A daemon that dies by <signal> while a hook runs stops the hook and the program it started
    Given Ladderback is serving on loopback with the plan "home"
    And the plan's after hook starts a program of its own and waits until it is let go
    When the daemon starts a backup of the plan "home"
    And the plan's after hook and its program are running
    And the daemon is sent <signal>, and has ended
    Then within 10 s neither the hook nor its program is running
    And nothing the daemon started is left running

    Examples:
      | signal  |
      | SIGKILL |
      | SIGHUP  |

  # A password command gets the grace a timed-out one does.
  @e2e
  Scenario Outline: A daemon that dies by <signal> while a password command runs stops the command and the program it started
    Given Ladderback is serving on loopback with the plan "home"
    And the plan's repository reads its password from a command that starts a program of its own and waits until it is let go
    When the owner has begun a backup of the plan "home"
    And the password command and its program are running
    And the daemon is sent <signal>, and has ended
    Then within 10 s neither the password command nor its program is running
    And nothing the daemon started is left running

    Examples:
      | signal  |
      | SIGKILL |
      | SIGHUP  |
