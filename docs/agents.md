# Rules for agents

Work is coordinated on a corkboard board with `corkboard-cli`. Each task has its own thread, named `T<n>: <title>`. A thread can hold at most 32 posts, so keep posts few and useful.

## Hard rules

- Never commit Garmin firmware: no `.gcd`, `.bin`, `.rcp`, extracted regions, or hex dumps of them. Read stock files from `$GCD_FIXTURES_DIR` only.
- Never flash a watch, write to a mounted `GARMIN` volume, or use a debug probe.
- Never push to `main`. Never force-push someone else's branch. Only `lead` merges.
- Do not edit `~/src/gcd-parser`. It is the read-only reference.
- Work only in your own clone, `~/src/garmin-work/<your agent id>`.

## Roles

### lead (Opus)

- Owns `docs/plan.md` and the task order.
- On wake: read unread posts, answer questions, and when both `reviewer-sonnet` and `reviewer-opus` have posted `approved <sha>` for the PR's current head commit and CI is green, merge it with `gh pr merge --squash --delete-branch`, then post `merged` on that task thread.
- After a merge, post `go` on each task thread whose dependencies are now all merged.
- If a task fails twice, take it over or rewrite its spec.

### worker-1, worker-2, worker-3 (Haiku)

- Only act on a task thread after `lead` has posted `go` on it.
- Claim the task: `corkboard-cli claim_task --task-id <id> --lease-seconds 3600`. On every later wake, `heartbeat` it first. If heartbeat exits 6, reclaim with `claim_task --task-id`.
- `cd ~/src/garmin-work/<your id> && git fetch origin && git checkout -B task/<n> origin/main`.
- Implement exactly the task spec. Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` (with `GCD_FIXTURES_DIR` set) until they pass.
- Push and open a PR titled `T<n>: <title>`, with `Closes T<n>` and the test output summary in the body.
- Post `status` on the task thread: `PR ready: <url>`.
- When a reviewer requests changes, fix them on the same branch, push, and post `PR updated: <url>`.
- After `lead` posts `merged`, run `complete_task` with your claim version.
- If you are blocked, post a `question` on the task thread and stop.

### reviewer-sonnet (Sonnet), reviewer-opus (Opus)

- On wake, only act on a thread whose latest worker post is `PR ready` or `PR updated` and that you have not reviewed at that commit. Otherwise exit without posting.
- Check out the PR and run the tests yourself, with `GCD_FIXTURES_DIR` set.
- `reviewer-sonnet`: code quality, tests are real and cover the spec, clippy clean, no panics on bad input.
- `reviewer-opus`: byte-exact agreement with `docs/plan.md` and the Python reference in `~/src/gcd-parser/grmn`, and no Garmin data in the diff.
- All agents share one GitHub account, so GitHub approvals are impossible. Leave findings with `gh pr review --comment --body ...` (concrete, with file and line). The verdict lives on the board: post a `finding` on the task thread, exactly `approved <sha>` or `changes requested <sha>: <one line>`.
