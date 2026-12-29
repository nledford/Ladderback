# Decision 259: Which test tool do mutation runs use?

**Mutation runs keep `cargo test`; `.cargo/mutants.toml` sets no `test_tool`. Tests that need the process's spawn gate or a timing window to themselves run in isolation inside their test binary, so the unmutated baseline passes under `cargo test`** (recorded 2026-12-28, §13.1; #2087, part of #1747).

## Why

`cargo-mutants` runs each mutant's tests with `cargo test` unless `test_tool = "nextest"` is set. Because `cargo test` runs a test binary's tests on threads of one process, two baseline failures appeared when mutation testing sampled `platform` and `http-adapter` (#2087):

- `platform`'s priority tests that hold the process-wide spawn gate for a long time ran beside the tests that start tools under a two-second limit. The others saw the gate still held and timed out.
- `http-adapter`'s `a_request_in_flight_at_the_signal_is_answered` slept for a fixed time before signaling shutdown; under load the server had not yet reached the handler, so the connection was reset.

`nextest` would give each test its own process, but it cannot run the `harness = false` runners: `.config/nextest.toml` excludes `binary(acceptance)`. In `app`, that is the cucumber acceptance runner, which is the behavior coverage `cargo-mutants` relies on for every `app` mutant (§13.2). Switching the global test tool would silently stop running those scenarios during mutation testing. `cargo-mutants` has no per-package test tool, so keeping `cargo test` and fixing the tests is the durable choice.

## Decided

1. **No `test_tool` in `.cargo/mutants.toml`.** Mutation runs keep `cargo test`, including the `harness = false` acceptance runner in `app`.
2. **A test that holds process-wide state runs alone.** Platform's priority tests use a test-only `RwLock`: a test that holds the spawn gate while another could time out takes the write guard (`alone`), and tests that start tools or processes or measure time take the read guard (`beside_others`). The same pattern already keeps `hooks` and `secrets` tests safe under `cargo test`.
3. **A test waits for an event, not a delay.** The HTTP in-flight request test signals from the `/slow` handler and waits for that signal before signaling shutdown, so load cannot make the shutdown arrive before the request is in flight.
4. **Revisit only if the constraint changes.** If `nextest` can run `harness = false` binaries or `cargo-mutants` gains a per-package test tool, switching becomes possible; #2044's fake-clock limit is also designed for `cargo test` and would be re-read then.

## Considered and rejected

- **`test_tool = "nextest"` globally.** It would drop the acceptance runner from `app` mutation runs, weakening the gate's behavior coverage for a scheduling convenience.
- **Fixing only the platform test by shortening its hold.** Shorter sleeps still race; the lock names the invariant the tests share.
- **A per-package tool switch.** `cargo-mutants` has one `test_tool` for a run, and the acceptance runner must stay in the `app` run.
