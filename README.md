# agent-run-id

Generate, thread, and propagate unique **run IDs** (correlation IDs) through agent
sessions, tool calls, sub-agents, and HTTP requests.

When an agent fans out into nested tool calls and child agents, it becomes hard to
stitch the resulting logs, traces, and audit records back together. `agent-run-id`
gives every run a stable identity and a `parent_id` link, then lets you carry that
identity across process and network boundaries via HTTP headers.

The crate is **dependency-free** — it relies only on the Rust standard library.

## Features

- `RunContext` — an immutable record of a run's identity: a UUID v4 `run_id`, an
  optional `parent_id`, and an ISO 8601 UTC `created_at` timestamp.
- Parent/child relationships via `RunContext::child`, so nested runs form a chain.
- Serialization to and from a `HashMap<String, String>` (`to_dict` / `from_dict`).
- HTTP header propagation with `inject_headers` / `extract_headers`, using the
  `X-Run-Id` and `X-Parent-Run-Id` headers (header lookup is case-insensitive).
- Thread-local "current run" storage: `set_current`, `get_current`, `clear_current`.

## Installation

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
agent-run-id = "0.1"
```

Or from this repository directly:

```toml
[dependencies]
agent-run-id = { git = "https://github.com/MukundaKatta/agent-run-id-rs" }
```

## Usage

### Creating runs and children

```rust
use agent_run_id::RunContext;

let root = RunContext::new(None);
let child = root.child(None);

assert_eq!(child.parent_id, Some(root.run_id.clone()));
assert_ne!(child.run_id, root.run_id);
```

### Propagating across HTTP

```rust
use agent_run_id::{RunContext, inject_headers, extract_headers};
use std::collections::HashMap;

let ctx = RunContext::new(None);

// Outbound: add X-Run-Id (and X-Parent-Run-Id if present) to your headers.
let headers = inject_headers(&ctx, &HashMap::new());

// Inbound: rebuild the context on the receiving side.
let recovered = extract_headers(&headers).unwrap();
assert_eq!(recovered.run_id, ctx.run_id);
```

### Thread-local current run

```rust
use agent_run_id::{RunContext, set_current, get_current, clear_current};

set_current(RunContext::new(None));
let current = get_current().expect("a run is set");
clear_current();
```

## API overview

| Item | Description |
| --- | --- |
| `RunContext::new(parent_id)` | Create a context with a fresh UUID v4 `run_id`. |
| `RunContext::child(name)` | Create a child whose `parent_id` is this run's `run_id`. |
| `RunContext::to_dict()` / `from_dict()` | Convert to/from a `HashMap<String, String>`. |
| `inject_headers(ctx, headers)` | Return headers with `X-Run-Id` / `X-Parent-Run-Id` added. |
| `extract_headers(headers)` | Rebuild a `RunContext` from headers, or `None` if `X-Run-Id` is absent. |
| `set_current` / `get_current` / `clear_current` | Thread-local current-run storage. |

## Tech stack

- **Language:** Rust (2021 edition)
- **Dependencies:** none (standard library only)

> Note: `run_id` values use a fast, non-cryptographic pseudo-random generator. They
> are intended for correlation and tracing, not for security-sensitive purposes.

## Building and testing

```sh
cargo build
cargo test
```

## License

MIT
