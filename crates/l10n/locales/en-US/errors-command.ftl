## Command-line codes: what a command says when it cannot start (technical design §4.5)

# The command has no folder to keep the configuration in.
# `LADDERBACK_CONFIG_DIR` is an environment variable, typed as it is: keep it a string literal.
error-config-folder-unknown = { -brand-name } has no folder to keep its configuration in, so it did nothing. Set { "LADDERBACK_CONFIG_DIR" } to a folder, or run as a user who has a home folder.

# The command could not start the runtime it works on.
# $detail (text): the operating system's message. It is shown as it came.
error-runtime-unavailable = { -brand-name } could not start the runtime it works on, so it did nothing. Check the limits on open files and threads for the user { -brand-name } runs as, then try again.
    .with-detail = { -brand-name } could not start the runtime it works on, so it did nothing ({ $detail }). Check the limits on open files and threads for the user { -brand-name } runs as, then try again.
