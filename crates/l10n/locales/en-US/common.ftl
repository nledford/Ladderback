### Words and helpers every surface shares, and the messages of the API's error
### and warning codes (technical design §8.4). A code's message is named after
### its name on the wire: `error-<code>` or `warning-<code>`.
###
### What a person types or looks up elsewhere, such as an address, an option or
### a header, is a string literal: `{ "--allowed-host" }`. It is no text of a
### language, so no translation changes it, and a pseudolocale leaves it as it is.

# The product's name. A message that says it uses this term.
-brand-name = Ladderback

## Words of the glossary (technical design §3.1). A message that says one
## uses its term, so a translation says it one way everywhere. A term that
## has more than one form takes `form`: "one" for one of it, "other" for
## more than one, as the sentence means, not as a count.

# The repository's index: the list of what each pack holds.
-index = index

# A rustic snapshot.
-snapshot = { $form ->
   *[one] snapshot
    [other] snapshots
}

# A pack: a file of the repository's data.
-pack = { $form ->
   *[one] pack
    [other] packs
}

# A rustic repository.
-repository = repository

# What lets a program other than a browser, such as MCP connect mode, use the API while sign-in is on.
-api-token = { $form ->
   *[one] API token
    [other] API tokens
}

# Ladderback's own log lines since the daemon started, the newest of them, which the Log page shows.
-recent-log = recent log

# macOS's grant that opens a program's way into Mail, Messages, Safari and other programs' data. Use the name System Settings shows for it in this language.
-full-disk-access = Full Disk Access

# The folders a plan dry run may read, set by a person on the Settings page. A plan dry run counts what a draft plan would back up without backing anything up.
-dry-run-allowlist = dry-run allowlist

# A computer, virtual machine or container running Ladderback, whatever it runs on; the hub is one too (technical design §3.1; §16, decision 133). Not an AI agent, which is a program that acts through MCP or the API.
-machine = { $form ->
   *[one] machine
    [other] machines
}

# The machine that runs with `--hub`: it holds the registry of the machines that pair with it, who owns what, and their history (technical design §3.1).
-hub = { $form ->
   *[one] hub
    [other] hubs
}

