# Decision 77: Which characters Go prints

**Go's `strconv.Quote` uses tables generated from Unicode 17 and Unicode 15; both quoted forms are masked where they differ.** Go 1.27 uses Unicode 17, and Go 1.21–1.26 uses Unicode 15 (updated for #408, §10.2, I4). Neither depends on Rust's `Debug`.

Decided:

1. **Go's rule, Go's data.** `unicode.IsPrint` takes a letter, mark, number, punctuation or symbol (general categories L, M, N, P and S) and the space, by the categories of the Unicode version its `unicode` package was generated from (`unicode.Version`). The table holds exactly those characters of that version's `UnicodeData.txt`, as sorted, merged ranges of code points; a surrogate, a private-use, a format or an unassigned code point is not in it. `go_prints` looks a character up by binary search. `"` and `\` are in it, and `go_quoted` escapes them before it asks.
2. **Generated, not written.** `crates/domain/src/secrets/go_print.rs` and `go_print_15.rs` hold the current and older tables. The script reads a given `UnicodeData.txt` or downloads it from unicode.org; `--legacy 15.0.0` generates the older table.
3. **Pinned to Go's own answer.** Every-character tests compare the count of characters escaped and a hash of every quoted form with Go 1.27.3 and Go 1.26.0. When rclone moves to a Go on a newer Unicode version, regenerate the current table and pin its answer.

Why:

- **`Debug` is not Go and changes with the toolchain.** Rust 1.100 escapes every grapheme extender, a combining mark after a letter too, and prints U+0558, which Unicode 17 hasn't assigned, so under it a secret holding such a character was not masked as rclone quotes it. Corrections for `Debug`'s escapes (`DEBUG_ESCAPES_GO_PRINTS`) would have to follow every toolchain; Go's data follows only rclone's Go.
- **A table over a crate.** A Unicode crate brings its own version, which need not be Go's, and a dependency to `domain`; 741 ranges are about 6 KiB in the binary.

An rclone built with Go older than 1.21 can still quote some characters differently; that residual risk is §10.2's.
