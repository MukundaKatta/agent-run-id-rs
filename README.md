# agent-run-id

[![CI](https://github.com/MukundaKatta/agent-run-id-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/MukundaKatta/agent-run-id-rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](#license)

Generate, thread, and propagate unique **run IDs** (correlation IDs) through
agent sessions, tool calls, sub-agents, and HTTP requests.

When an agent kicks off a run, you usually want a single identifier that follows
every log line, span, and downstream HTTP call so you can stitch the whole trace
back together afterwards. `agent-run-id` gives you that identifier, plus
parent/child relationships for sub-agents and helpers to inject and recover the
ID from HTTP headers.

- **Zero dependencies** — pure Rust standard library only.
- **Stdlib UUID v4** generation (version and variant bits set per RFC 4122).
- **Parent/child chains** so sub-agent runs link back to their caller.
- **HTTP header propagation** via `X-Run-Id` / `X-Parent-Run-Id`
  (case-insensitive on extraction).
- **Thread-local "current run"** for ambient access without plumbing the
  context through every function.

> Note: run IDs are generated from a fast, non-cryptographic PRNG. They are
> intended for correlation and tracing, **not** for security tokens or anything
> requiring unguessable randomness.

## Install

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
agent-run-id = { git = "https://github.com/MukundaKatta/agent-run-id-rs" }
```

Or, once published to crates.io:

```toml
[dependencies]
agent-run-id = "0.1"
```

## Quick start

```rust
use agent_run_id::{RunContext, inject_headers, extract_headers};
use std::collections::HashMap;

// Start a top-level run.
let root = RunContext::new(None);
println!("run_id = {}", root.run_id);

// Spawn a sub-agent run that links back to the parent.
let child = root.child(Some("retriever"));
assert_eq!(child.parent_id, Some(root.run_id.clone()));

// Propagate the IDs onto an outgoing HTTP request.
let mut outgoing = HashMap::new();
outgoing.insert("Authorization".to_owned(), "Bearer …".to_owned());
let outgoing = inject_headers(&child, &outgoing);
assert_eq!(outgoing["X-Run-Id"], child.run_id);

// On the receiving side, recover the context from the request headers.
let recovered = extract_headers(&outgoing).expect("X-Run-Id present");
assert_eq!(recovered.run_id, child.run_id);
assert_eq!(recovered.parent_id, Some(root.run_id));
```

### Ambient "current run" per thread

When you do not want to thread the context through every call, install it on the
current thread and read it back wherever you need it:

```rust
use agent_run_id::{current_or_new, get_current, set_current, clear_current, RunContext};

// Establish a run for this thread, reusing one if it already exists.
let ctx = current_or_new();

// Anywhere downstream on the same thread:
let same = get_current().unwrap();
assert_eq!(same.run_id, ctx.run_id);

// Replace or clear as needed.
set_current(RunContext::new(None));
clear_current();
assert!(get_current().is_none());
```

## API

### `struct RunContext`

Immutable identity for a single run.

| Field        | Type             | Description                                            |
| ------------ | ---------------- | ------------------------------------------------------ |
| `run_id`     | `String`         | UUID v4 hex string (32 lowercase hex chars, no dashes) |
| `parent_id`  | `Option<String>` | `run_id` of the parent run, or `None` for a top-level run |
| `created_at` | `String`         | Compact ISO-8601 UTC timestamp of creation             |

Methods:

- `RunContext::new(parent_id: Option<String>) -> RunContext` — fresh run with a
  new `run_id`.
- `ctx.child(name: Option<&str>) -> RunContext` — new run whose `parent_id` is
  `ctx.run_id`.
- `ctx.to_dict() -> HashMap<String, String>` — serialize to a string map
  (`run_id`, `created_at`, and `parent_id` when present).
- `RunContext::from_dict(&HashMap<String, String>) -> Option<RunContext>` —
  reconstruct from such a map; returns `None` if `run_id` is missing.

### Thread-local current run

- `current_or_new() -> RunContext` — return the thread's current run, creating
  and installing a fresh top-level one if none is set.
- `set_current(ctx: RunContext)` — set (replace) the thread's current run.
- `get_current() -> Option<RunContext>` — clone of the thread's current run.
- `clear_current()` — remove the thread's current run.

### HTTP header propagation

- `inject_headers(&RunContext, &HashMap<String, String>) -> HashMap<String, String>`
  — return a copy of `headers` with `X-Run-Id` (and `X-Parent-Run-Id` when a
  parent is present) added. Existing headers are preserved.
- `extract_headers(&HashMap<String, String>) -> Option<RunContext>` —
  reconstruct a `RunContext` from headers using **case-insensitive** key lookup;
  returns `None` if no run-id header is present.
- `header_names() -> (&'static str, &'static str)` — the `(run_id, parent_run_id)`
  header names.
- Constants `HEADER_RUN_ID` (`"X-Run-Id"`) and `HEADER_PARENT_RUN_ID`
  (`"X-Parent-Run-Id"`).

## Development

```sh
cargo build
cargo test          # unit + integration + doc tests
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

## License

Licensed under the [MIT License](LICENSE).
