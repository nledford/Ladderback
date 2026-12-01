Feature: Under systemd, a daemon whose scheduler stops passing is restarted
  A daemon whose scheduler hung starts no backup, though it still runs and
  answers. systemd runs the service Ladderback installs (`install-service`,
  `features/cli/service.feature`) and keeps a watchdog for it: the daemon
  says it is ready at its scheduler's first pass, which can wait minutes
  for the keyring service, the network or a slow secret, and from then on
  feeds the watchdog every 15 seconds while its scheduler passes. Once the scheduler
  hasn't passed for 5 minutes and 30 seconds, the feeding stops, and after
  90 seconds unfed systemd stops the daemon, in order, and starts it again
  (technical design §5; §16, decisions 196 and 201). Only a daemon a
  service manager runs (`serve --service-managed`) tells it anything.
  launchd on macOS has no watchdog.

  Here the service manager is a stand-in that keeps what it heard, on the
  daemon's own clock, and restarts the daemon once 90 seconds pass with no
  feed after it said it is ready.

  Scenario: The daemon says it is ready at its scheduler's first pass, which can take minutes
    A first pass that waits minutes for the keyring service, the network or
    a slow `command` secret would get the daemon killed at every start, in a
    loop, if the watchdog started with the daemon. systemd gives the start
    15 minutes, past the longest of those waits, and stops a daemon that
    isn't ready by then, which hung before its first pass.

    Given the daemon runs under a service manager with a 90-second watchdog
    And the daemon's scheduler hasn't passed yet
    When 10 minutes pass on the daemon's clock
    Then the service manager hasn't heard that the daemon is ready
    And the service manager hasn't restarted the daemon
    When the daemon's scheduler passes every 30 seconds
    And 1 second passes on the daemon's clock
    Then the service manager has heard that the daemon is ready
    And the watchdog was fed as the daemon said it is ready

  Scenario: A scheduler that keeps passing keeps the watchdog fed
    Given the daemon runs under a service manager with a 90-second watchdog
    And the daemon's scheduler passes every 30 seconds
    When 60 minutes pass on the daemon's clock
    Then the watchdog never went more than 15 seconds unfed
    And the service manager hasn't restarted the daemon

  Scenario: A daemon whose scheduler stops passing is restarted
    Given the daemon runs under a service manager with a 90-second watchdog
    And the daemon's scheduler passes every 30 seconds
    And 10 minutes pass on the daemon's clock
    When the daemon's scheduler stops passing
    And 5 minutes pass on the daemon's clock
    Then the service manager hasn't restarted the daemon
    When 3 more minutes pass on the daemon's clock
    Then the watchdog was last fed within 5 minutes and 30 seconds of the scheduler's last pass
    And the service manager restarted the daemon within 7 minutes of the scheduler's last pass

  Scenario: A ready notice the service manager didn't hear is told again
    Given the daemon runs under a service manager with a 90-second watchdog
    And the service manager can't be reached
    And the daemon's scheduler passes every 30 seconds
    When 5 seconds pass on the daemon's clock
    Then the service manager hasn't heard that the daemon is ready
    When the service manager can be reached again
    And 1 second passes on the daemon's clock
    Then the service manager has heard that the daemon is ready
    And the watchdog was fed as the daemon said it is ready

  Scenario: A service manager that keeps no watchdog is told only that the daemon is ready
    Given the daemon runs under a service manager that keeps no watchdog
    And the daemon's scheduler passes every 30 seconds
    When 10 minutes pass on the daemon's clock
    Then the service manager has heard that the daemon is ready
    And the service manager heard nothing else

  @e2e
  Scenario: A daemon its service manager runs says it is ready, then feeds the watchdog
    Given a service manager listens for the agent's notices, with a 2-second watchdog
    And Ladderback is serving on loopback under a service manager
    Then the service manager hears that the agent is ready, then that it is alive
    And the service manager hears that the agent is alive again within 2 seconds

  @e2e
  Scenario: A daemon that begins to stop feeds the watchdog no more
    A stop the daemon makes, systemd's own among them, feeds no more, so a
    stop that hangs is the watchdog's to end too.

    Given a service manager listens for the agent's notices, with a 2-second watchdog
    And Ladderback is serving on loopback under a service manager
    Then the service manager hears that the agent is ready, then that it is alive
    When the service manager stops the agent just after it is fed
    Then the service manager heard nothing from the agent once it began to stop

  @e2e
  Scenario: A daemon started by hand tells no service manager anything
    A `NOTIFY_SOCKET` a daemon started by hand inherits, from a terminal
    that a service runs, isn't its own manager's.

    Given a service manager listens for the agent's notices, with a 2-second watchdog
    And Ladderback is serving on loopback, started by hand
    Then the service manager hears nothing from the agent for 3 seconds

  @e2e
  Scenario: A watchdog kept for another process isn't fed
    systemd names the process its watchdog is for in `WATCHDOG_PID`; a
    daemon that isn't that process says it is ready and feeds nothing.

    Given a service manager listens for the agent's notices, with a 2-second watchdog for another process
    And Ladderback is serving on loopback under a service manager
    Then the service manager hears that the agent is ready
    And the service manager hears nothing from the agent for 3 seconds
