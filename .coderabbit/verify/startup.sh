#!/usr/bin/env bash
# The startup script of CodeRabbit Verify's environment (#1825). Verify runs
# it before each run, from the checkout of the code under test, in the
# snapshot .coderabbit/verify/setup.sh prepared. It starts the daemon as
# `just try --demo` does, which first rebuilds the web UI and the binary the
# pull request changed: on scratch folders, on the demo history, with no
# admin password, so sign-in is off. It listens on loopback at a fixed port,
# which the tester's browser inside the sandbox reaches, and the script ends
# once the daemon answers, with its log in $log.
set -euo pipefail

port=9899
log=/tmp/ladderback-verify.log

cd "$(git rev-parse --show-toplevel)"
export PATH="$HOME/.local/node/bin:$HOME/.cargo/bin:$PATH"

nohup just try --demo serve --listen "127.0.0.1:$port" > "$log" 2>&1 &
pid=$!
echo "startup: building and starting Ladderback (process $pid); its log is $log"

# The rebuild comes first, so the wait allows for it; the daemon itself
# answers within seconds of starting.
for _ in $(seq 1 600); do
    if curl -sf "http://127.0.0.1:$port/api/v1/status" > /dev/null; then
        echo "startup: Ladderback is ready at http://127.0.0.1:$port/"
        exit 0
    fi
    if ! kill -0 "$pid" 2>/dev/null; then
        echo "startup: Ladderback stopped before it was ready; the end of its log:" >&2
        tail -n 50 "$log" >&2
        exit 1
    fi
    sleep 2
done
echo "startup: Ladderback wasn't ready after 20 minutes; the end of its log:" >&2
tail -n 50 "$log" >&2
exit 1
