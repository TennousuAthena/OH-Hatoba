# OH-Hatoba development

This is a history-preserving downstream of scarletkc/Hatoba. Read `README.ohos.md` and
`platform/harmonyos/docs/upstream-updates.md` before changing platform boundaries.

- Keep React business UI, vault formats, SSH algorithms, AI workflows and sync protocol shared.
  Platform implementations live in `platform/harmonyos`, `scripts/harmonyos` and the isolated
  `apps/desktop/src/ipc/harmonyos` transport. Do not copy business modules into an OHOS tree.
- `createCommandApi` in the existing IPC adapter is the single command/argument mapping. Its
  generated inputs come from upstream bindings. Never hand-edit `*.generated.*` files or build
  a second command table. Regenerate and review with `node scripts/harmonyos/contracts.mjs --write`.
- Preserve the desktop/mock hosts. A production Harmony build must fail visibly when its native
  host is missing, and must never fall back to mock data or demo file paths.
- The OHOS Rust target reports `target_os="linux"`, `target_env="ohos"`. Do not import desktop
  Linux crates or test `target_os="ohos"`.
- Minimum API20, ARM64, both `2in1` and `tablet`. New SDK APIs need compatibility guards and
  device evidence; successful compilation is not successful device validation.
- Keep synced configurations for unsupported local processes intact. Device capabilities are
  local; no stdio MCP, local shell, desktop updater or SSH-agent discovery in the common v1.
- Do not print or commit signing material, credentials, user vaults, transcripts or terminal
  contents. Base build profiles stay unsigned. Local signing data belongs in ignored files.
- Run contract checks, host-boundary checks, TypeScript checks, IPC tests and native probe tests
  after changing a boundary. Record target/SDK and distinguish host tests from device tests.
- An upstream version bump requires an explicit candidate commit, compatibility audit, reviewed
  generated diff, desktop regressions and OHOS validation. Do not advance the baseline JSON to
  silence failed checks. Do not force-push shared history or create external PRs unasked.

# Agent notes for Hatoba

What a coding agent must know before changing this repository. Rules that only some tasks need are
in the [guides by task](#guides-by-task). Where another doc already states a rule, this file or a
guide points to it and that doc wins. The rest is stated only here and in the guides: the owner's
calls on copy, translations, prompts, docs, comments and shipping.

The owner's sessions follow all of it. An agent that works for an outside contributor follows
[CONTRIBUTING.md](CONTRIBUTING.md) where it asks for more: the pull request template, a linked
issue, screenshots, branch names, every check, and a change that keeps to its issue.

## Never

- Never break a [core principle](docs/hatoba-spec.md#32-core-principles) or the
  [security model](docs/hatoba-spec.md#4-security-model-and-encryption). Nothing sent to the
  frontend holds the vault key, a private key or a password in plaintext.
- Never change the security model, encryption, a data format or the sync protocol before the owner
  agrees, and change the spec in the same pull request:
  [CONTRIBUTING.md](CONTRIBUTING.md#include-what-the-issue-needs).
- Never edit an existing migration, and never change the app version outside a
  [release](docs/releasing.md): [CONTRIBUTING.md](CONTRIBUTING.md#open-a-pull-request).
- Stated only here: no `Co-authored-by` trailer that credits a coding agent, in a commit or a pull
  request body. A squash merge copies those trailers from the branch's commits into the commit on
  `main`.

## Guides by task

Read a guide before you start a task it covers:

- [Copy and UI](docs/house-rules/copy-and-ui.md): changes to what users see or read: the UI and
  how it looks or behaves, text in any language including error messages, the README, the website,
  the built-in `hatoba` skill, release notes and posts.
- [Design language](docs/design.md): building or restyling a screen: which component and token to
  use.
- [The assistant's prompt](docs/house-rules/assistant-prompt.md): changes to what the assistant's
  model reads: its system prompt, the tools' descriptions and schemas, and the notes and tool
  results in its messages, most of them in `crates/hatoba-ai/src/tools/`.
- [Pull requests](docs/house-rules/pull-requests.md): opening, updating or merging a pull request,
  answering its reviews, and posting any comment on GitHub.

## Branches and commits

Stated only here, for the owner's sessions.

- Start from the latest `main`: run `git fetch origin main`, then branch from `origin/main`, or
  fast-forward a branch that has no commits yet (`git merge --ff-only origin/main`). A session's
  worktree can be cut from a local `main` that lags behind what other sessions merged.
- On long work, commit a checkpoint whenever a milestone is done.

## Build and check

- `pnpm dev` runs the frontend in a browser on a mock backend with sample data, and
  `hatoba-desktop` needs one `pnpm build` before the first `cargo` command:
  [development guide](docs/development.md).
- Stated only here: CI checks every pull request, so locally run only the tests and checks that
  cover what you changed, and never rerun one on code that hasn't changed since you, the author or
  CI ran it.
- CI fails on stale TypeScript bindings and on a Worker change without a new Worker version:
  [bindings](docs/development.md#update-the-typescript-bindings),
  [Worker version](docs/development.md#raise-the-worker-version).

## What a change also updates

- A change to UI, settings or a feature updates the built-in `hatoba` skill:
  [Keep the built-in skill current](docs/development.md#keep-the-built-in-skill-current).
- A change to the `hatoba` command updates `HELP`, not the coding agents' skill:
  [Keep the coding agents' skill short](docs/development.md#keep-the-coding-agents-skill-short).

## Docs and comments

Stated only here.

- The code is the source of truth for what Hatoba does. When a doc or a comment describes it
  differently, the code wins: fix or delete the description. Rules are the opposite case: code that
  breaks a core principle, the security model, a data format or the sync protocol is a bug in the
  code.
- Don't write into a doc how the code works. Docs hold what can't be read from the code: how to
  build, use and release the app, rules and scope, the contracts with what is deployed separately,
  and why a decision was made.
- Docs record no verification status, such as "verified on a real Mac" or "not yet tested on
  Linux". Ask the owner what has been checked.
- Comments say why, not what: a reason, an invariant, a trap, or a fact about an external system.
  Before writing a comment that explains what code does, try a better name or a smaller function.
- Code, tests and comments cite a spec section only for a rule, a format or a protocol they keep.

## Deciding on your own

Stated only here.

Decide yourself, and say what you chose in one line of the pull request or reply: all wording in
every language, including strings the owner wrote earlier; layout and interaction details; which of
two reasonable options to take. Don't hand these back as a list of uncertain spots, screenshots for
the owner to judge, or a menu of options. When the owner asks "is this reasonable?" or "what do
others do?", check
[comparable apps](docs/hatoba-spec.md#32-core-principles) and come back with a decision.

Fix a small problem you find outside the change along with it, and say what you fixed in the same
line. Report a larger one and leave it alone. A problem that belongs to another open pull request of
the owner's goes there as a comment.

Ask the owner first about
[positioning copy](docs/house-rules/copy-and-ui.md#readme-website-and-built-in-skill) and anything
published under the owner's name, about departing from what comparable apps do in either direction,
and about product scope: adding or removing a settings page, a feature, or the way into one.

External contributors get no work on copy, translations, docs, prompts or how the UI looks. When
their pull request still gets these wrong after a review, keep their logic and rewrite everything a
user or the model reads in an owner pull request, with `Co-authored-by: <contributor>` in its body
(#234 became #242).
