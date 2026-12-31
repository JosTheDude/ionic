# Ionic MVP: contract

The full scope is in [design-scope.md](design-scope.md). This file is what the MVP builds and the interfaces its parts share. If code and this file disagree, fix one of them in the same change.

## In

- `cli/`: one Rust binary, `ionic`. Capture, counting, day view, corrections, random checks, weekly recap, export, SSH pairing, login, sync, fingerprints.
- `web/`: one Bun server with Postgres. Landing page, Navauth sign-in, device linking, live dashboard, public profile, settings, sync API.
- Claude Code and Codex, read from their session logs. **Ionic never edits another tool's settings.**

## Out, on purpose

Hooks, Cursor, billing, teams, Hack Club submissions, `ionic share`, self-update, a desktop app, email sign-in, a local socket API (commands read SQLite directly).

## Counting

Time is split into 10-second slices, `slice = unix_seconds / 10`. An hour has 360, a local day usually 8640. Each slice gets one `State` and at most one project. Constants live in `rules.rs` with `RULES_VERSION`; bump it when any changes.

First match wins:

1. A correction covers the slice.
2. **Working**: there was input at or before and at or after the slice, at most 60 s apart.
3. **Reviewing**: an agent reply arrived, no newer prompt was sent in that session, an input happened in the last 120 s, and the time since the reply is within `20 s + words / 4 s`, at most 600 s.
4. **Estimated Working**: a `Typed` prompt with no desktop input within 120 s of it. Covers the slices just before the prompt: the smaller of the gap since that session's last reply and `reply_words / 4 + prompt_words * 1.5` seconds, at most 300 s. `estimated = true`.
5. **Unclear**: no turn is running, the desktop shows an app and the last input was up to 300 s ago; or an `App` prompt with no desktop input within 120 s, over the same span as rule 4.
6. **Agent alone**: a turn is running. Watching it without input counts here.
7. **Away**.

`Auto` prompts never create time. Their replies contribute no reading time to later estimates. Sessions are scoped to a machine and tool. "Your time" = Working + Reviewing + anything the user confirmed. A slice counts once, whatever ran in parallel. A manual clock range must have unambiguous endpoints. A range across a clock change counts elapsed time.

Project, first match wins: correction; for time up to 300 s before a prompt, that prompt's project (stop at the previous prompt); the most recent prompt's project within 30 minutes while an AI tool's or terminal's app is in front; an app rule; none. An Agent-alone slice takes the project of the most recently started running turn.

Agent time = slices with at least one turn running. Agent-hours = the sum over sessions. A turn with no end is closed at its last seen event.

## Events

`cli/src/model.rs` is the source of truth. Events are append-only and `uniq` makes ingestion idempotent. No event may hold prompt text, reply text, code, commands or file names; only counts, timings, app names, session ids and the project.

Project identity: the Git root of the working directory, resolving worktrees to the main repository. `key` is `git:<host/owner/repo>` from `origin` if there is one, else `path:<machine>:<sha256 of the canonical path>`. `name` is the folder name.

## Sync API

JSON over HTTPS. CLI calls carry `Authorization: Bearer ion_...`. Errors are `{"error": {"code": "...", "message": "..."}}`.

`POST /api/device/start` `{"device_name"}` → `{"device_code","user_code","verify_url","interval":3,"expires_in":600}`

`POST /api/device/poll` `{"device_code"}` → `202 {"status":"pending"}`, `200 {"token","handle"}`, or `410` code `expired`

`GET /api/v1/me` → `{"handle","public","url"}`

`PUT /api/v1/sync` → `{"ok":true,"hours":n,"seals":n}`

```json
{
  "device": {"id": "uuid", "name": "macbook"},
  "tz": "Europe/London",
  "hours": [{
    "hour": 498000,
    "rules": 2,
    "projects": [{"key": "sha256 hex of the project key", "name": "beam", "you": "<base64, 45 bytes>", "agent": "<base64, 45 bytes>"}]
  }],
  "seals": [{"seq": 1, "root": "<64 hex>", "count": 412, "sealed_at": 1798700000}]
}
```

- `hour` = `unix_seconds / 3600`. A mask has 360 bits; slice `i` is byte `i / 8`, bit `i % 8`, least significant first. Time without a project uses key `""` and name `""`.
- An hour replaces that device's earlier upload for the same hour. An empty `projects` clears it. At most 200 hours and 2 MB per request. Reject hours more than 1 in the future.
- Merging devices: a slice counts once. A named project beats no project. If devices still disagree, the device with more `you` bits in that hour wins, then the smaller device id. `agent` masks are ORed.
- A future hour beyond the allowance returns 400 `hour_in_future`. Other invalid requests return 400 `invalid_request`, oversized bodies return 413 `too_large`, and server failures return 500 `server_error`.
- A token belongs to the first device id it syncs; another id gets `409` code `device_mismatch`. `429` means wait for `Retry-After` and try again.
- Seals are append-only. The same `seq` with a different `root` is rejected with `409` code `seal_conflict`.

`DELETE /api/v1/device` signs this device out. Account deletion is in web settings and removes everything.

## Seals

Every hour the CLI seals events ingested since the last seal, in id order. Leaf = `sha256(0x00 || salt || canonical event JSON)`, with a random 16-byte salt per event. Node = `sha256(0x01 || left || right)`; an odd node moves up unchanged. A seal proves the record existed then, not that it was true. Say so wherever it is shown.

## Privacy on the web

A new account's public page shows handle, daily and weekly totals. Project names appear only if the owner publishes that project. The sign-up screen says this and has the off switch, before the page goes live.
