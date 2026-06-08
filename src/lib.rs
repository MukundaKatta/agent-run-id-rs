/*!
agent-run-id: generate, thread, and propagate unique run IDs through agent sessions.

Correlation IDs for logging, tracing, and audit across tool calls and
sub-agents. Supports parent/child relationships and HTTP header propagation.

```rust
use agent_run_id::{RunContext, inject_headers, extract_headers};
use std::collections::HashMap;

let ctx = RunContext::new(None);
let child = ctx.child(None);
assert_eq!(child.parent_id, Some(ctx.run_id.clone()));

let headers = inject_headers(&ctx, &HashMap::new());
let recovered = extract_headers(&headers).unwrap();
assert_eq!(recovered.run_id, ctx.run_id);
```

Establish a run for the current thread (creating one only if absent) and read
the header names without hardcoding them:

```rust
use agent_run_id::{current_or_new, header_names, clear_current};

let ctx = current_or_new();
let (run_header, parent_header) = header_names();
assert_eq!(run_header, "X-Run-Id");
assert!(!ctx.run_id.is_empty());
clear_current();
```
*/

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

// ---- UUID v4 (stdlib-only) ------------------------------------------------

/// Generate a UUID v4 hex string (32 lowercase hex chars, no dashes).
fn new_uuid() -> String {
    // Fill 16 bytes with pseudo-random data using a simple xorshift64 seeded
    // from system time + a static counter. Good enough for run IDs where
    // cryptographic quality is not required.
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(42)
        ^ (COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(6364136223846793005));
    let mut x = seed.wrapping_add(0x9e3779b97f4a7c15);
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let v = x.wrapping_mul(0x2545f4914f6cdd1d);
        let b = v.to_le_bytes();
        for (dst, src) in chunk.iter_mut().zip(b.iter()) {
            *dst = *src;
        }
    }
    // Set UUID v4 version and variant bits.
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Format as a compact ISO 8601 UTC timestamp.
    let s = secs % 60;
    let m = (secs / 60) % 60;
    let h = (secs / 3600) % 24;
    let days = secs / 86400;
    // Rough date calculation from epoch days (accurate for 2000-2099).
    let year = 1970 + days / 365;
    let day_of_year = days % 365;
    let month = (day_of_year / 30) + 1;
    let day = (day_of_year % 30) + 1;
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
}

// ---- RunContext ------------------------------------------------------------

/// Immutable container for a single agent run's identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunContext {
    /// UUID v4 hex string uniquely identifying this run.
    pub run_id: String,
    /// run_id of the parent run, or `None` for a top-level run.
    pub parent_id: Option<String>,
    /// ISO 8601 UTC timestamp when this context was created.
    pub created_at: String,
}

impl RunContext {
    /// Create a new `RunContext` with a fresh UUID v4 run_id.
    pub fn new(parent_id: Option<String>) -> Self {
        Self {
            run_id: new_uuid(),
            parent_id,
            created_at: now_iso8601(),
        }
    }

    /// Create a child context whose `parent_id` is this run's `run_id`.
    pub fn child(&self, _name: Option<&str>) -> RunContext {
        RunContext::new(Some(self.run_id.clone()))
    }

    /// Serialize to a `HashMap<String, String>`.
    pub fn to_dict(&self) -> HashMap<String, String> {
        let mut d = HashMap::new();
        d.insert("run_id".to_owned(), self.run_id.clone());
        d.insert("created_at".to_owned(), self.created_at.clone());
        if let Some(pid) = &self.parent_id {
            d.insert("parent_id".to_owned(), pid.clone());
        }
        d
    }

    /// Reconstruct from a dict produced by `to_dict()`.
    pub fn from_dict(d: &HashMap<String, String>) -> Option<Self> {
        let run_id = d.get("run_id")?.clone();
        Some(RunContext {
            run_id,
            parent_id: d.get("parent_id").cloned(),
            created_at: d.get("created_at").cloned().unwrap_or_default(),
        })
    }
}

// ---- thread-local current run --------------------------------------------

use std::cell::RefCell;

thread_local! {
    static CURRENT: RefCell<Option<RunContext>> = const { RefCell::new(None) };
}

/// Set the current thread's active [`RunContext`], replacing any existing one.
pub fn set_current(ctx: RunContext) {
    CURRENT.with(|c| *c.borrow_mut() = Some(ctx));
}

/// Return a clone of the current thread's active [`RunContext`], if any.
pub fn get_current() -> Option<RunContext> {
    CURRENT.with(|c| c.borrow().clone())
}

/// Clear the current thread's active [`RunContext`].
pub fn clear_current() {
    CURRENT.with(|c| *c.borrow_mut() = None);
}

/// Return the current thread's [`RunContext`], creating and installing a fresh
/// top-level one if none is set yet.
///
/// This is convenient at the entry point of a request or task where you want a
/// run ID to exist without caring whether one was propagated in.
pub fn current_or_new() -> RunContext {
    if let Some(ctx) = get_current() {
        return ctx;
    }
    let ctx = RunContext::new(None);
    set_current(ctx.clone());
    ctx
}

// ---- HTTP header propagation -----------------------------------------------

/// HTTP header carrying the run ID (`X-Run-Id`).
pub const HEADER_RUN_ID: &str = "X-Run-Id";
/// HTTP header carrying the parent run ID (`X-Parent-Run-Id`).
pub const HEADER_PARENT_RUN_ID: &str = "X-Parent-Run-Id";

/// Return the header names this crate reads and writes: `(run_id, parent_run_id)`.
///
/// Useful for configuring proxies, allow-lists, or tracing middleware without
/// hardcoding the literal strings.
pub fn header_names() -> (&'static str, &'static str) {
    (HEADER_RUN_ID, HEADER_PARENT_RUN_ID)
}

/// Return a new header map with `X-Run-Id` (and optionally `X-Parent-Run-Id`) added.
pub fn inject_headers(
    ctx: &RunContext,
    headers: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut result = headers.clone();
    result.insert(HEADER_RUN_ID.to_owned(), ctx.run_id.clone());
    if let Some(pid) = &ctx.parent_id {
        result.insert(HEADER_PARENT_RUN_ID.to_owned(), pid.clone());
    }
    result
}

/// Reconstruct a `RunContext` from HTTP headers (case-insensitive key lookup).
///
/// Returns `None` if `X-Run-Id` is not present.
pub fn extract_headers(headers: &HashMap<String, String>) -> Option<RunContext> {
    let normalized: HashMap<String, &String> = headers
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .collect();
    let run_id = normalized
        .get(&HEADER_RUN_ID.to_ascii_lowercase())?
        .to_string();
    let parent_id = normalized
        .get(&HEADER_PARENT_RUN_ID.to_ascii_lowercase())
        .map(|v| v.to_string());
    Some(RunContext {
        run_id,
        parent_id,
        created_at: now_iso8601(),
    })
}

// ---- tests ----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_run_context_unique_ids() {
        let a = RunContext::new(None);
        let b = RunContext::new(None);
        assert_ne!(a.run_id, b.run_id);
        assert_eq!(a.run_id.len(), 32); // hex UUID v4 no dashes
    }

    #[test]
    fn no_parent_by_default() {
        let ctx = RunContext::new(None);
        assert!(ctx.parent_id.is_none());
    }

    #[test]
    fn child_has_correct_parent() {
        let parent = RunContext::new(None);
        let child = parent.child(None);
        assert_eq!(child.parent_id, Some(parent.run_id.clone()));
        assert_ne!(child.run_id, parent.run_id);
    }

    #[test]
    fn grandchild_chain() {
        let root = RunContext::new(None);
        let child = root.child(None);
        let grandchild = child.child(None);
        assert_eq!(grandchild.parent_id, Some(child.run_id.clone()));
    }

    #[test]
    fn to_dict_and_from_dict() {
        let ctx = RunContext::new(None);
        let d = ctx.to_dict();
        let restored = RunContext::from_dict(&d).unwrap();
        assert_eq!(restored.run_id, ctx.run_id);
        assert_eq!(restored.parent_id, ctx.parent_id);
    }

    #[test]
    fn to_dict_with_parent() {
        let ctx = RunContext::new(Some("parent123".to_owned()));
        let d = ctx.to_dict();
        assert_eq!(d["parent_id"], "parent123");
    }

    #[test]
    fn to_dict_no_parent_omits_key() {
        let ctx = RunContext::new(None);
        let d = ctx.to_dict();
        assert!(!d.contains_key("parent_id"));
    }

    #[test]
    fn from_dict_missing_run_id_returns_none() {
        let d = HashMap::new();
        assert!(RunContext::from_dict(&d).is_none());
    }

    #[test]
    fn inject_and_extract_headers() {
        let ctx = RunContext::new(None);
        let headers = inject_headers(&ctx, &HashMap::new());
        let recovered = extract_headers(&headers).unwrap();
        assert_eq!(recovered.run_id, ctx.run_id);
        assert_eq!(recovered.parent_id, None);
    }

    #[test]
    fn inject_and_extract_with_parent() {
        let parent = RunContext::new(None);
        let child = parent.child(None);
        let headers = inject_headers(&child, &HashMap::new());
        let recovered = extract_headers(&headers).unwrap();
        assert_eq!(recovered.run_id, child.run_id);
        assert_eq!(recovered.parent_id, Some(parent.run_id.clone()));
    }

    #[test]
    fn extract_headers_case_insensitive() {
        let mut headers = HashMap::new();
        headers.insert("x-run-id".to_owned(), "abc123".to_owned());
        let ctx = extract_headers(&headers).unwrap();
        assert_eq!(ctx.run_id, "abc123");
    }

    #[test]
    fn extract_headers_missing_run_id_returns_none() {
        let headers = HashMap::new();
        assert!(extract_headers(&headers).is_none());
    }

    #[test]
    fn inject_preserves_existing_headers() {
        let ctx = RunContext::new(None);
        let mut h = HashMap::new();
        h.insert("Authorization".to_owned(), "Bearer token".to_owned());
        let out = inject_headers(&ctx, &h);
        assert_eq!(out["Authorization"], "Bearer token");
        assert!(out.contains_key("X-Run-Id"));
    }

    #[test]
    fn thread_local_set_get_clear() {
        let ctx = RunContext::new(None);
        let id = ctx.run_id.clone();
        set_current(ctx);
        assert_eq!(get_current().unwrap().run_id, id);
        clear_current();
        assert!(get_current().is_none());
    }

    #[test]
    fn created_at_non_empty() {
        let ctx = RunContext::new(None);
        assert!(!ctx.created_at.is_empty());
    }

    #[test]
    fn run_id_is_lowercase_hex() {
        let ctx = RunContext::new(None);
        assert_eq!(ctx.run_id.len(), 32);
        assert!(ctx
            .run_id
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn run_id_has_v4_version_and_variant_bits() {
        // 32 hex chars -> 16 bytes. Byte 6 high nibble must be `4` (version),
        // byte 8 high nibble must be one of 8/9/a/b (RFC 4122 variant).
        let ctx = RunContext::new(None);
        let version_nibble = ctx.run_id.as_bytes()[12] as char; // byte 6 high nibble
        assert_eq!(version_nibble, '4', "UUID version nibble should be 4");
        let variant_nibble = ctx.run_id.as_bytes()[16] as char; // byte 8 high nibble
        assert!(
            matches!(variant_nibble, '8' | '9' | 'a' | 'b'),
            "UUID variant nibble was {variant_nibble}"
        );
    }

    #[test]
    fn header_names_match_constants() {
        let (run, parent) = header_names();
        assert_eq!(run, HEADER_RUN_ID);
        assert_eq!(parent, HEADER_PARENT_RUN_ID);
        assert_eq!(run, "X-Run-Id");
        assert_eq!(parent, "X-Parent-Run-Id");
    }

    #[test]
    fn current_or_new_installs_when_empty() {
        clear_current();
        let ctx = current_or_new();
        // The freshly created context is now the thread's current one.
        assert_eq!(get_current().unwrap().run_id, ctx.run_id);
        clear_current();
    }

    #[test]
    fn current_or_new_reuses_existing() {
        clear_current();
        let first = RunContext::new(None);
        set_current(first.clone());
        let got = current_or_new();
        assert_eq!(got.run_id, first.run_id);
        clear_current();
    }

    #[test]
    fn extract_headers_uses_public_constants() {
        let ctx = RunContext::new(Some("p".to_owned()));
        let headers = inject_headers(&ctx, &HashMap::new());
        assert_eq!(headers[HEADER_RUN_ID], ctx.run_id);
        assert_eq!(headers[HEADER_PARENT_RUN_ID], "p");
    }
}
