# Decision 226: A running step's speed, time left and time running are measured on the daemon's clock

**A progress bar measures a running step's speed and time left from the daemon's own stamps (`at`), over a window of the last minutes sized to the engine's gaps, and tells the time left only once that window's pace holds steady. It shows how long the operation has run, moved on each minute by the page's own clock and held by Pause. A bar that hears nothing for three times its longest gap says "Last report at …" in place of its speed. A speed or a time running that changes alone is never told again to a screen reader, one timer serves every reason the bar waits, and nothing on the wire changes** (recorded 2026-12-13, the maintainer's decision; #1329, #2328).

It amends [decision 83](83-a-progress-bar-a-screen-reader-can-reach.md) items 4 and 7. It ships in slices after this one: the daemon's clock first, then the window, the speed, the time left, the time running and the stale line (#1329).

## Context

- A backup has one bar of bytes. Its total comes only when a walk of the whole source ends, while data already moves, and a source the walk can't size never gets one.
- Its count is bytes read or matched, not uploaded: an unchanged file or an already stored chunk counts its whole size at once, so a later backup races at GiB/s and then slows to the new data's pace.
- Reports come in bursts, one per pack. On a home uplink a pack of about 42 MiB means a minute or more of silence, then a burst at disk speed [INFERENCE from the code and arithmetic; not measured]. A stall sends nothing.
- The daemon stamps every report it shows with `at`. On the hub's path `at` is in whole seconds and comes about every 6 s.
- Today's `Pace` averages since the first report the page saw, timed by when the page received each report. So a replay after a reconnect, or a card hearing the same reading again on every fleet read, stretches its measure.
- The issue asks for the speed, the time left and the time a backup has run. An estimate that swings (backrest#652) is what a reader distrusts.

## Decided

1. **Samples on the daemon's clock.** A sample is a report's `at` and count. A report without `at`, or whose operation can't be named, measures nothing. A new measure starts when the operation, the step, or the count goes back, or `at` goes back; learning the total doesn't restart it. A reading with the same `at` as the latest only raises its count, so a reading heard again changes nothing. One sample is kept per 5 s.
2. **The window** is the last `clamp(3 × longest gap, 5 min, 30 min)` of `at`, the longest gap being the longest between two reports of the measure. Its anchor is the newest kept sample at or before the window's edge.
3. **The speed** is the count done across the window over its span, in whole-number arithmetic, shown once the span is at least `max(30 s, 2 × longest gap)` and the speed is above zero. It is a size a second through the `size` helper, with no rounding of its own: "Going through { $speed } a second" (`ui-progress-speed`). Every bar of bytes shows it; a counter or a spinner doesn't.
4. **The time left** is the rest of the total at the window's speed, in today's buckets ("less than a minute", whole minutes, whole hours from 59 min 30 s). It is told only with a total not yet reached, a speed shown, the window's two halves within 2× of each other, and, since the measure began, 1 % of the total done or 2 minutes watched by `at`. It hides while the halves disagree and comes back when they agree.
5. **Time running.** "Running for …" is the latest `at` less the operation's start, plus the page's own monotonic time since that `at` arrived. It is shown in whole minutes, or hours and minutes, never seconds, and a negative one reads "under a minute". It is recomputed each minute. While the page's "Pause live updates" holds it stays as it was, and on resume it is recomputed at once. Every page that shows a bar shows it, the Operations page too.
6. **Stalled.** Once the page's time since the latest `at` arrived reaches `clamp(3 × longest gap, 2 min, 30 min)`, the bar shows "Last report at …" (`ui-progress-reported`) in place of its speed and time left. Only a newer `at` ends it, never a reading heard again, and Pause holds it.
7. **What a screen reader hears (A3).** No live region and nothing announced; the lines sit inside the bar, whose children are presentational. The value text carries the latest speed and time running, but a change to either alone is never news: `Teller` compares the value without them, so a focused bar re-tells only on what it re-tells today.
8. **One timer.** The bar waits on one timer for the earliest of the 30 s hold, staleness and the time running's next minute, and handles every reason due when it wakes.
9. **No wire change.** Every path that feeds a bar already carries `at`, and the start is already beside it (the Started column, a paired machine's `started_at`). Neither `OperationProgress` nor `MachineProgressDto` changes, and `app` doesn't.

## Why

- **The daemon's clock** makes a page that opens late, reconnects or hears a reading again tell the same, and subtracts daemon instants only from daemon instants, so no clock skew enters.
- **A window sized to the gaps** always holds several pack cycles, so bursts average out; a fixed short window held one or two bursts and swung 2× or never showed.
- **The steadiness gate** keeps a later backup's unchanged-file race from telling "about 2 minutes" before hours of new data.
- **The page's monotonic clock for time running** keeps it moving through minutes with no report, as a stopped number would mislead, and follows the dashboard's minute-granular, pausable `TimeText` (#1882), so it meets 2.2.2.
- **Three times the longest gap before "stalled"** never calls a healthy pack upload stuck, and reusing "Last report at …" says one fact in one phrase, already translated.
- **"Going through"** promises the processing speed the engine reports, never an upload speed.

## Alternatives rejected

- **A 60 s window with the speed after 10 s** (the maintainer's first answer): with pack bursts it swung 2× or showed nothing.
- **Timing reports by the page's clock** (today's `Pace`): replays and repeated readings stretch it.
- **An exponentially weighted average:** its weight is per report, and reports come in bursts, so a burst swamps it and its span can't be gated in time.
- **The speed sent by the daemon:** it changes `OperationProgress` and `MachineProgressDto`, a wire change needing an `-rc.1` under decision 224, for samples the page already has.
- **Two significant figures:** `size` can't express them, and they flicker.
- **A time running that changes only on a report:** it freezes at a wrong duration through a spinner, a pack upload or a stall.

## Known limits

- The speed is processing, not upload: the time left errs high in a later backup's new-data phase until the window steadies. A bar without a total shows a speed and no time left.
- A hub card measures from whole-second samples about every 6 s; the 30 s floor keeps that to about ±3 %.
- A paired card whose machine runs two operations at once alternates between them, restarts its measure and shows no speed; keeping one progress per operation is a hub wire change (#2337).
- A daemon clock stepped back restarts the measure. After a reconnect's replay, the time running undercounts until the next report.
