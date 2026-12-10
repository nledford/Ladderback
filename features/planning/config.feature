Feature: An agent's configuration
  An agent is configured with the repositories it backs up into and the plans
  that say what to back up, when, and how much history to keep. The
  configuration is kept as one whole: it is loaded exactly as it was saved,
  and it is accepted only when its parts agree with each other. A person edits
  the file it is kept in, so a value that makes no sense is refused by what it
  was meant to be, never guessed at, and a refusal never repeats a command,
  which may hold a secret (invariant I4).

  Rule: A store holds one configuration, and the last one saved is it

    Scenario: A new agent has an empty configuration
      When the configuration is loaded
      Then the loaded configuration has 0 repositories
      And the loaded configuration has 0 plans

    Scenario: A saved configuration is loaded next
      Given a repository "nas"
      And a plan "home" backing up "/home/demo" into "nas"
      When the configuration is saved
      And the configuration is loaded
      Then the loaded configuration has 1 repository
      And the loaded configuration has the plan "home" backing up "/home/demo" into "nas"

    Scenario: The last save wins
      Given a repository "nas"
      And a plan "home" backing up "/home/demo" into "nas"
      And the configuration is saved
      And the plan "home" is dropped
      And a plan "docs" backing up "/home/demo/docs" into "nas"
      When the configuration is saved
      And the configuration is loaded
      Then the loaded configuration has 1 plan
      And the loaded configuration has the plan "docs" backing up "/home/demo/docs" into "nas"

  Rule: A configuration is accepted only when its plans agree with it

    Scenario: A plan must back up into a repository the configuration has
      Given a repository "nas"
      And a plan "home" backing up "/home/demo" into "nas"
      And a plan "work" backing up "/home/demo/work" into "cloud"
      When the configuration is built
      Then the configuration is refused because plan number 2, "work", names the repository "cloud", which it doesn't have

    Scenario: Plan IDs are unique
      Given a repository "nas"
      And a plan "home" backing up "/home/demo" into "nas"
      And a plan "work" backing up "/home/demo/work" into "nas"
      And a plan "home" backing up "/home/demo/other" into "nas"
      When the configuration is built
      Then the configuration is refused because plan number 3, "home", repeats the ID of an earlier plan

    Scenario: A plan needs something to back up
      Given a repository "nas"
      And a plan "home" backing up nothing into "nas"
      When the configuration is built
      Then the configuration is refused because plan number 1, "home", backs up nothing

    Scenario: The first plan to break a rule is the one reported
      Given a repository "nas"
      And a plan "home" backing up nothing into "nas"
      And a plan "work" backing up "/home/demo/work" into "cloud"
      When the configuration is built
      Then the configuration is refused because plan number 1, "home", backs up nothing

    Scenario: A configuration whose plans agree is accepted
      Given a repository "nas"
      And a repository "cloud"
      And a plan "home" backing up "/home/demo" into "nas"
      And a plan "work" backing up "/home/demo/work" into "cloud"
      When the configuration is built
      Then the configuration is accepted

  Rule: A repository has one name in a configuration

    Scenario: Two names for one location are refused
      Given a repository "nas"
      And a repository "nas-2" at the location of "nas"
      When the configuration is built
      Then the configuration is refused because "nas" and "nas-2" are one repository

  Rule: What a configuration doesn't say gets a safe default

    Scenario: A schedule says only when, and keeps the other defaults
      Given a repository "nas"
      And a plan "home" backing up "/home/demo" into "nas"
      And the plan "home" follows the cron expression "0 * * * *"
      When the configuration is built
      Then the plan "home" runs on the cron expression "0 * * * *"
      And the plan "home" makes up for a run it missed
      And the plan "home" runs on any power source
      And the plan "home" adds no jitter
      And the plan "home" runs on the machine's local time
      And the plan "home" has the overlap policy "skip"

    Scenario: A plan without a schedule runs only when asked
      Given a repository "nas"
      And a plan "home" backing up "/home/demo" into "nas"
      When the configuration is built
      Then the plan "home" has no schedule

    Scenario: A repository nobody said anything about is not maintained from here
      Given a repository "nas"
      When the configuration is built
      Then the repository "nas" has the maintenance "none"
      And the repository "nas" groups snapshots by "host,label,paths"

    Scenario: An agent runs one operation at a time unless told otherwise
      When the configuration is built
      Then the agent runs 1 operation at a time

  Rule: A value that makes no sense is refused by what it was meant to be

    Scenario Outline: A value the model can't use is refused
      When the <kind> "<value>" is read
      Then the value is refused as <kind>

      Examples:
        | kind             | value                  |
        | hostname         |                        |
        | source           | home/demo              |
        | glob-file        | .excludes              |
        | locale           | en_US                  |
        | restore-folder   | ladderback-restore     |
        | repository-alias | Not A Slug             |
        | concurrency      | 0                      |
        | nice             | 20                     |
        | cron             | every day              |
        | cron             | 0 0 31 2 *             |
        | duration         | 5 parsecs              |
        | interval         | 30s                    |
        | interval         | 367 days               |
        | interval         | 1 parsec               |
        | overlap          | sometimes              |
        | attempts         | 0                      |
        | attempts         | 101                    |
        | keep-count       | -2                     |
        | keep-within      | -1d                    |
        | maintenance      | sometimes              |
        | group-by         | color                 |
        | on-failure       | explode                |
        | hook-command     | echo 'never closed     |
        | hook-program     | ./notify.sh --done     |
        | hook-program     | ~/bin/notify           |
        | trusted-proxy    | 127.0.0.1              |
        | trusted-proxy    | 192.0.2.10             |
        | trusted-proxy    | unix:                  |
        | proxy-socket     | ladderback.sock        |

    Scenario Outline: A cron expression with a name or an "L" where it doesn't belong is refused
      When the cron "<expression>" is read
      Then the value is refused as cron

      Examples:
        | expression  |
        | 0 0 * * jan |
        | mon * * * * |
        | 0 0 1 * L   |
        | 0 0 * * 1,L |

    Scenario Outline: A value at the edge of what is allowed is accepted
      When the <kind> "<value>" is read
      Then the value is accepted as <kind>

      Examples:
        | kind             | value                  |
        | hostname         | demo-host              |
        | source           | /home/demo             |
        | glob-file        | /home/demo/.excludes   |
        | locale           | en-US                  |
        | restore-folder   | /srv/restores          |
        | repository-alias | nas                    |
        | concurrency      | 64                     |
        | nice             | 19                     |
        | cron             | @daily                 |
        | duration         | 366 days               |
        | interval         | 1m                     |
        | interval         | 366 days               |
        | overlap          | skip                   |
        | overlap          | queue                  |
        | attempts         | 100                    |
        | attempts         | 1                      |
        | keep-count       | -1                     |
        | keep-within      | 2 years                |
        | maintenance      | hub                    |
        | group-by         |                        |
        | on-failure       | warn                   |
        | hook-command     | notify-send 'all done' |
        | hook-program     | notify-send done       |
        | hook-program     | /opt/demo/notify done  |
        | trusted-proxy    | unix:caddy             |
        | trusted-proxy    | unix:1000              |
        | proxy-socket     | /run/ladderback.sock   |

  Rule: A refused hook command is never repeated

    Scenario: A command written as one string is split into words
      When the hook-command "notify-send 'backup done' --urgency=low" is read
      Then the value is accepted as hook-command
      And the hook runs the program "notify-send"
      And the hook's arguments are "backup done" and "--urgency=low"

    Scenario: A refused command is not repeated
      When the hook-command "login --password hunter2 'never closed" is read
      Then the value is refused as hook-command
      And the refusal doesn't mention "hunter2"

  @e2e
  Rule: The configuration is kept in a file that a person edits

    Scenario: A valid file is loaded as it was written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]
        """
      When the agent loads the config file
      Then the agent has the plan "home" backing up "/home/demo" into "nas"
      And the config file is exactly as it was written

    Scenario: A key nobody knows is refused where it is written, and no secret is repeated
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password = "CANARY-inline-password"
        color = "red"
        """
      When the agent loads the config file
      Then the load is refused because the key "repositories.nas.color" is unknown
      And the refusal points at line 6 of the config file
      And the refusal never shows "CANARY-inline-password"

    Scenario: A relative glob file is refused where it is written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]
        glob-files = ["/home/demo/.excludes"]
        iglob-files = ["excludes.txt"]
        """
      When the agent loads the config file
      Then the load is refused because the glob file "plans[0].iglob-files[0]" is not an absolute path
      And the refusal points at line 12 of the config file

    Scenario: A location longer than a job takes is refused where it is written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "{a location of 65537 bytes}"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      Then the load is refused because the location "repositories.nas.repository" is longer than 64 KiB
      And the refusal points at line 4 of the config file

    Scenario: An option longer than a job takes is refused where it is written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "opendal:s3"
        password-env = "DEMO_PASSWORD"
        options = { endpoint = "{a value of 65537 bytes}" }
        """
      When the agent loads the config file
      Then the load is refused because the option "repositories.nas.options.endpoint" is longer than 64 KiB
      And the refusal points at line 6 of the config file

    Scenario: More options than a job takes are refused where they are written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "opendal:s3"
        password-env = "DEMO_PASSWORD"
        options = { {65 options} }
        """
      When the agent loads the config file
      Then the load is refused because "repositories.nas.options" holds more than 64 options
      And the refusal points at line 6 of the config file

    Scenario: A relative path on this machine is refused where it is written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "backups/demo-repo"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      Then the load is refused because the path "repositories.nas.repository" is not an absolute path
      And the refusal points at line 4 of the config file

    Scenario: An rclone location on this machine's disk named by a relative path is refused where it is written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "rclone::local:backups/demo-repo"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      Then the load is refused because the path "repositories.nas.repository" is not an absolute path
      And the refusal points at line 4 of the config file

    Scenario: An rclone flag that names a file by a relative path is refused where it is written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "rclone:demo-remote:backups"
        password-env = "DEMO_PASSWORD"
        options = { rclone-command = "rclone serve restic --log-file rclone.log" }
        """
      When the agent loads the config file
      Then the load is refused because the path "repositories.nas.options.rclone-command" is not an absolute path
      And the refusal points at line 6 of the config file

    Scenario: A file with two entries for one location is refused, naming both
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [repositories.nas-2]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      Then the load is refused because "nas" and "nas-2" are one repository

    Scenario: Two entries for one folder are refused however its path is written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [repositories.nas-2]
        repository = "local:/srv/demo-repo/"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      Then the load is refused because "nas" and "nas-2" are one repository

    Scenario: A file with two entries for one repository ID is refused, naming both
      Given a config file holding:
        """
        schema = 1

        [repositories.laptop]
        repository = "sftp:demo@nas:/srv/demo-repo"
        repository-id = "0707070707070707070707070707070707070707070707070707070707070707"
        password-env = "DEMO_PASSWORD"

        [repositories.mounted]
        repository = "/Volumes/nas/demo-repo"
        repository-id = "0707070707070707070707070707070707070707070707070707070707070707"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      Then the load is refused because "laptop" and "mounted" are one repository

    Scenario: A file that doesn't say which version it is in is refused
      Given a config file holding:
        """
        [agent]
        concurrency = 2
        """
      When the agent loads the config file
      Then the load is refused because the file names no schema version
      And the config file is exactly as it was written

    Scenario: A file from a newer version is refused and left as it is
      Given a config file holding:
        """
        schema = 99

        [hub]
        url = "https://hub.example.lan:9899"
        """
      When the agent loads the config file
      Then the load is refused because the file is in version 99 and the agent reads version 1
      And the config file is exactly as it was written
      And no earlier version of the config file is kept

    Scenario: Secrets are kept as references when the configuration is saved again
      Given the file "{scratch}/s3-key" holds "CANARY-file-secret"
      And a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "s3:s3.example.lan/demo-bucket"
        password-command = "security find-generic-password -s demo-nas -w"
        options = { key = "${file:{scratch}/s3-key}" }
        """
      When the agent loads the config file
      And the agent saves the configuration it loaded
      Then the saved config file gives the repository "nas" the "password-command" "security find-generic-password -s demo-nas -w"
      And the saved config file gives the repository "nas" the option "key" as "${file:{scratch}/s3-key}"
      And the saved config file doesn't hold "CANARY-file-secret"

    Scenario: The old file is kept before a migration replaces it
      Given a config file holding:
        """
        schema = 1

        [agent]
        name = "demo-host"
        """
      And the agent reads version 2 of the format, where an agent's name became its hostname
      When the agent loads the config file
      Then the agent's hostname is "demo-host"
      And the history of the config file holds the old file exactly as it was written
      And the config file now says it is in version 2

    Scenario: A comment a person wrote survives a save
      Given a config file holding:
        """
        # The demo laptop's agent, written by hand.
        schema = 1

        [agent]
        concurrency = 1        # how many operations run at once

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"
        maintenance = "none"   # the hub may own it later
        """
      When the agent loads the config file
      And the agent saves the configuration it loaded with the repository "cloud" at "/srv/demo-cloud" added
      Then the config file reads:
        """
        # The demo laptop's agent, written by hand.
        schema = 1

        [agent]
        concurrency = 1        # how many operations run at once

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"
        maintenance = "none"   # the hub may own it later

        [repositories.cloud]
        repository = "/srv/demo-cloud"
        password-env = "DEMO_PASSWORD"
        """
      And the history of the config file holds the old file exactly as it was written

    Scenario: A repository a save adds comes with its further locations, before the plans and their comments
      Given a config file holding:
        """
        schema = 1

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        # The home folder, every night.
        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]

        # How long the history goes back.
        [plans.retention]
        keep-daily = 7
        """
      When the agent loads the config file
      And the agent saves the configuration it loaded with the repository "usb" at "/Volumes/demo-usb/repo" added, with its ID "0707070707070707070707070707070707070707070707070707070707070707" and a further location at "/srv/demo-usb-copy"
      Then the config file reads:
        """
        schema = 1

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [repositories.usb]
        repository = "/Volumes/demo-usb/repo"
        repository-id = "0707070707070707070707070707070707070707070707070707070707070707"
        password-env = "DEMO_PASSWORD"

        [[repositories.usb.locations]]
        repository = "/srv/demo-usb-copy"

        # The home folder, every night.
        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]

        # How long the history goes back.
        [plans.retention]
        keep-daily = 7
        """

    Scenario: A setting a save changes is changed where it is written, beside its comment
      Given a config file holding:
        """
        schema = 1

        [agent]
        nice = 10
        concurrency = 1        # how many operations run at once

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      And the agent saves the configuration it loaded with 2 operations at a time
      Then the config file reads:
        """
        schema = 1

        [agent]
        nice = 10
        concurrency = 2        # how many operations run at once

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"
        """

    Scenario: A repository a save removes goes with the comment directly above it, and what is above that stays
      Given a config file holding:
        """
        schema = 1

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"
        # password-env = "OLD_PASSWORD"

        # The old USB drive, retired.
        [repositories.usb]
        repository = "/Volumes/demo-usb/repo"
        password-env = "DEMO_PASSWORD"
        """
      When the agent loads the config file
      And the agent saves the configuration it loaded without the repository "usb"
      Then the config file reads:
        """
        schema = 1

        # The NAS in the hall cupboard.
        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"
        # password-env = "OLD_PASSWORD"
        """

    Scenario: A schedule's time zone and interval and a plan's overlap policy are loaded as they were written
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]
        schedule = { cron = "30 2 * * *", timezone = "europe/berlin" }
        overlap = "queue"

        [[plans]]
        id = "mail"
        repository = "nas"
        sources = ["/home/demo/mail"]
        schedule = { every = "90 minutes" }
        """
      When the agent loads the config file
      Then the plan "home" runs on the cron expression "30 2 * * *" in the time zone "Europe/Berlin"
      And the plan "home" has the overlap policy "queue"
      And the plan "mail" runs every 90 minutes
      And the plan "mail" has the overlap policy "skip"
      And the config file is exactly as it was written

    Scenario: An overlap policy a save adds follows the plan's last setting, and the comments stay
      Given a config file holding:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        # The home folder, every night on Berlin's clock.
        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]
        schedule = { cron = "30 2 * * *", timezone = "Europe/Berlin" }
        retry = { attempts = 3, backoff = "10m" }
        # The plans for the other folders go below.
        """
      When the agent loads the config file
      And the agent saves the configuration it loaded with the plan "home" queueing a run that comes due while its last is still going
      Then the config file reads:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        # The home folder, every night on Berlin's clock.
        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]
        schedule = { cron = "30 2 * * *", timezone = "Europe/Berlin" }
        retry = { attempts = 3, backoff = "10m" }
        overlap = "queue"
        # The plans for the other folders go below.
        """

  @e2e
  Rule: A secret written in the file is pointed out when the daemon starts, by its setting and never its value

    Scenario: A password in a repository's location is pointed out by the setting that holds it
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "rest:https://demo:CANARY-location-password@backup.example.com/nas"
        repo-hot = "rest:https://demo:CANARY-hot-password@hot.example.com/nas"
        password-env = "DEMO_PASSWORD"
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon warns that the address in the setting "repository" of the repository "nas" holds a password
      And the daemon warns that the address in the setting "repo-hot" of the repository "nas" holds a password
      And the daemon's log never shows "CANARY-location-password"
      And the daemon's log never shows "CANARY-hot-password"

    Scenario: A credential in an rclone location is pointed out with rclone's own configuration as its place
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "rclone::sftp,host=nas.example.com,pass=CANARY-rclone-pass:/backups"
        password-env = "DEMO_PASSWORD"
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon warns that the address in the setting "repository" of the repository "nas" holds a credential that belongs in rclone's own configuration
      And the daemon's log never shows "CANARY-rclone-pass"

    Scenario: A password in a further location's address is pointed out by the setting and the location's position
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        repository-id = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        password-env = "DEMO_PASSWORD"

        [[repositories.nas.locations]]
        repository = "rest:https://demo:CANARY-further-password@backup.example.com/nas"
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon warns that the address in the setting "repository" of location 2 of the repository "nas" holds a password
      And the daemon's log never shows "CANARY-further-password"

    Scenario Outline: A location with no password written in it is not pointed out
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "<location>"
        password-env = "DEMO_PASSWORD"
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon gives no warning about the repository "nas"

      Examples:
        | location                                                            |
        | rest:https://backup.example.com/nas                                 |
        | rest:https://demo@backup.example.com/nas                            |
        | rest:https://demo:${DEMO_REST_PASSWORD}@backup.example.com/nas      |
        | rest:https://demo:${file:/run/demo/password}@backup.example.com/nas |
        | rest:https://backup.example.com:8000/nas@2026                       |
        | rclone:demo-remote:backups/token=2024                               |
        | rclone::sftp,host=nas.example.com,bypass_cache=true:/backups        |

  # Decision 80, point 7: whoever answers at the address can read the
  # credentials, with one location as with several. The page lists no
  # locations for a repository of one, so neither does the warning.
  @e2e
  Rule: A repository that sends its credentials where an impostor could read them is pointed out when the daemon starts, never by its address

    Scenario: A repository of one location that sends its credentials over plain HTTP is pointed out
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "rest:http://demo:${file:/run/demo/password}@nas.example.com:8000/"
        password-env = "DEMO_PASSWORD"
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon warns that the repository "nas" sends its credentials over plain HTTP
      And the daemon's log names no location by its position
      And the daemon's log never shows "nas.example.com"

    Scenario: A hot address that sends its credentials over plain HTTP is pointed out
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        repo-hot = "rest:http://demo:${file:/run/demo/password}@hot.example.com:8000/"
        password-env = "DEMO_PASSWORD"
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon warns that the repository "nas" sends its credentials over plain HTTP
      And the daemon's log never shows "hot.example.com"

  @e2e
  Rule: A glob that can never match is pointed out when the daemon starts and on its plan's row, with the whole path to write instead
    rustic matches a glob with a slash in the middle against the whole path,
    from the root of the file system, and a backup walks whole paths: such a
    glob written from the source, as a profile run from inside its source
    folder may have it, matches nothing, and the run says nothing of it. The
    glob is kept as written, as rustic would read it.

    Scenario Outline: A glob with a slash in the middle, written from the source, is pointed out with its whole path
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/user"]
        <key> = ["<glob>"]
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon warns that the glob "<glob>" of the plan "home" matches nothing, and to write "<whole path>" instead

      Examples:
        | key    | glob                     | whole path                               |
        | iglobs | !.local/share/containers | !/home/user/.local/share/containers      |
        | globs  | !docker/data/app/temp    | !/home/user/docker/data/app/temp         |
        | globs  | !./projects/build/       | !/home/user/projects/build/              |
        | iglobs | documents/reports        | /home/user/documents/reports             |

    Scenario Outline: A glob rustic matches where it is written is not pointed out
      Given the daemon's config file holds:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/user"]
        iglobs = ["<glob>"]
        """
      When the daemon is started with "--listen 127.0.0.1:0 --plain"
      Then the daemon gives no warning about the plan "home"

      Examples:
        | glob                                | why                                      |
        | !/home/user/.local/share/containers | the whole path                           |
        | !.cache                             | no slash: it matches at any depth        |
        | !.cache/                            | a slash at the end only marks a folder   |
        | !**/containers/storage              | `**/` matches at any depth               |
        | !home/user/.cache                   | the whole path, less its first slash     |

    Scenario: The plans list carries the warning on the plan's row, and none on a plan whose globs match
      Given Ladderback is serving on loopback with no repositories
      And the config file Ladderback serves from is written as:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/user"]
        iglobs = ["!.cache", "!.local/share/containers"]

        [[plans]]
        id = "photos"
        repository = "nas"
        sources = ["/home/user/photos"]
        iglobs = ["!/home/user/photos/.thumbnails", "!**/cache/tmp"]
        """
      When the client asks to list the plans
      Then the daemon lists the plan "home" with a warning that the glob "!.local/share/containers" matches nothing, and to write "!/home/user/.local/share/containers" instead
      And the daemon lists the plan "photos" with no warnings

  @e2e
  Rule: A schedule or an overlap policy the daemon can't use is refused through the API at its setting and line, past the ones it can use

    Scenario Outline: A refused schedule or overlap policy names its setting and line, and nothing else
      Given Ladderback is serving on loopback with no repositories
      And the config file Ladderback serves from is written as:
        """
        schema = 1

        [repositories.nas]
        repository = "/srv/demo-repo"
        password-env = "DEMO_PASSWORD"

        [[plans]]
        id = "home"
        repository = "nas"
        sources = ["/home/demo"]
        <accepted>
        <refused>
        """
      When the client sends {} to "/api/v1/repositories/nas/init"
      Then the refusal has status 503 and the typed code "config-invalid"
      And the refusal names the config setting "<key>" on line 12, and nothing more

      Examples:
        | accepted                                      | refused                                                   | key                        |
        | overlap = "queue"                             | schedule = { every = "30s" }                              | plans[0].schedule.every    |
        | overlap = "queue"                             | schedule = { every = "1 parsec" }                         | plans[0].schedule.every    |
        | overlap = "queue"                             | schedule = { cron = "@daily", timezone = "Mars/Olympus" } | plans[0].schedule.timezone |
        | overlap = "queue"                             | schedule = { cron = "@daily", timezone = "+02:00" }       | plans[0].schedule.timezone |
        | overlap = "queue"                             | schedule = { cron = "@daily", every = "6h" }              | plans[0].schedule          |
        | schedule = { every = "6h", timezone = "UTC" } | overlap = "sometimes"                                     | plans[0].overlap           |
