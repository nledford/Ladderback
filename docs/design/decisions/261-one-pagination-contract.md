# Decision 261: One pagination contract for REST lists

**Every REST list that can grow with history uses one page envelope, one opaque keyset cursor, a strict per-list `limit`, and one export window: `since` inclusive and `until` exclusive (recorded 2026-12-29, #2048).** The shared types live in `api::pagination`; adapters parse only what enters and call the shared limit, cursor, and time-window types, so a list cannot drift from the contract.

## The contract

- **Envelope.** A page is `{"items": [...], "next": "..."}`; `next` is absent on the last page. A failed store read is an error, never an empty page (#117). A list that already has a stated hard cap may stay unpaginated, and the audit table in #2048 records which ones do and their cap.
- **Limit.** `limit` states a default and maximum for each list. The parser refuses zero, values above the maximum, and non-numbers; nothing is clamped. The refusal is `400 invalid-arguments` with `field: "limit"` and `problem: "invalid"`. Operations history keeps 50 by default and 200 at most; snapshots use 50 and 200.
- **Opaque cursors.** `next` is a versioned token, `v1.` followed by hex of a JSON payload holding the list name, canonical filter pairs, and the last item's keyset key. A cursor that cannot decode, belongs to another list, or was issued under other filters is `400 invalid-cursor`, naming `cursor`. Clients echo `next`; they never build or edit one.
- **Order and consistency.** Every page has a documented unique order: operations by UUIDv7 ID newest first; snapshots by snapshot time newest first, then by ID ascending. Keyset positions stay valid across inserts: a newer row does not duplicate or displace rows already visited, and a deleted row's cursor still marks its place. Each page is read from one snapshot of its source; operations read rows and warning codes in one SQLite read transaction.
- **Filters.** Each list keeps its own filters (`plan` on operations; repository in the snapshot scope) and adds the shared RFC 3339 window. `since` is inclusive and `until` is exclusive on the operation's queued-at instant or the snapshot's time. A cursor issued with one set of filters is invalid under another.
- **Permissions.** Pagination filters rows after the same scope decision as before; it never widens what an API token, AI agent, or session may see (I4).

## Where it applies

Operations history and repository snapshots are the unbounded export lists today. Operations history's old `operations` field and raw operation-ID cursor become `items` and the opaque cursor in place (the API has one version until 1.0). The web UI, MCP, and tests move with them in the same change. Snapshot listing keeps its live read, one engine listing per page, and its page's order is the documented time-then-ID order.

The other lists are audited in #2048's table. Lists whose size has a hard cap from configuration, token limits, the daemon log ring, search caps, or fixed page caps stay unpaginated and state that cap in their row. The grouped snapshot list and the hub's machine lists remain unbounded follow-ups filed from #2048; they keep their current shapes until their own pagination change. Specialized paged reads (a snapshot folder's offset page, search's capped result, and a run log's line pages with their counters) keep their own metadata fields and cursors; they are not list pages and are not changed by this decision.

## Consequences

- A program exporting history or snapshots walks `next` until it is absent, with a page at the maximum limit bounded to the stated size.
- A malformed `limit`, changed filter, or foreign cursor fails loudly instead of silently returning a different page.
- New paginated lists reuse `PageLimits`, `PageCursor`, `TimeWindow`, and `PageDto<T>` from `crates/api/src/pagination.rs`; their contract tests cover decode failures, scope mismatches, strict range checks, and the inclusive/exclusive window edges.
