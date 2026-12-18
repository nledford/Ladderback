#!/usr/bin/env bash
# A scheduled cancellation may be a timeout or a job that never found a runner.
# Skipped jobs include mutation lanes that were not scheduled for this day.
set -euo pipefail
jq -r --argjson canceled "$2" 'any(.[]; . == "failure" or ($canceled and . == "cancelled"))' <<< "$1"
