# Numeric core-module ABI v1
SPDX-License-Identifier: Apache-2.0

A directory contains plugin.toml and plugin.wasm. The registry loads one directory
at a time, compiles once, and creates an isolated instance for every batch call.
The workspace wildcard makes this crate a member without root edits.

Exports (wasm32 core signatures):
- memory: unshared linear memory.
- kalq_alloc(len: i32) -> i32: allocate len bytes, return nonnegative byte offset.
- kalq_free(ptr: i32, len: i32): release the allocation.
  Legacy ABI-v1 exports dp_alloc/dp_free are also accepted with the same signatures.
- fn_<manifest function name>(in_ptr: i32, n_rows: i32, n_args: i32,
  out_ptr: i32) -> i32: zero means success; any other status is an error.

Each input column occupies n_rows * 8 contiguous bytes. Column j, row i
is at in_ptr + 8 * (j * n_rows + i). Values are little-endian IEEE754 f64
or two's-complement i64 according to the manifest, with no headers or padding.
Output is n_rows * 8 bytes of the declared numeric return type.
Allocations must be disjoint, remain valid across calls and memory growth, and
may not exceed the host cap. Zero-length allocations are permitted. There is one
function invocation per batch, never one per row. Inputs must have equal lengths;
nulls and nonnumeric types are rejected. Empty input lists imply zero rows.
Bool, strings, null bitmaps, components/WIT, SQL registration and network access
are future work. Nonzero status and traps return host errors; the instance is
discarded, including on allocation/free failure.

Permissions default to empty. Exact directory paths (relative to plugin directory,
or absolute), not globs, become WASI preview1 preopens under the same guest path.
fs_read grants read-only rights. fs_write requires the same path in fs_read and
grants read/write rights: this WASI provider cannot represent write-only preopens.
Write-only requests fail closed at call time.
Only explicitly named environment variables are copied. No stdio, arguments,
ambient filesystem, or sockets are inherited. net=true is rejected, never silently
granted. WASI preview1 standard clock/random services remain available.
Fuel, epoch deadline, one memory, one table (at most 10,000 elements), and a byte cap apply to start, allocator, function
and free calls. Calls on a registry are serialized so epoch timers cannot interrupt
another invocation. A timer is cancelled and joined on every return.

The finance example is WAT because this machine has no rustup/wasm target.
Tests compile it with wat; to install, compile plugin.wat to plugin.wasm beside
plugin.toml. npv_rate(rate, cf) computes cf/(1+rate) (one-period present value).
discount(value, rate, years) computes value/(1+rate)^years with nonnegative
i64 years; negative years are outside this example's domain.
The example bump allocator is intentionally simple; instances are per batch.
Run cargo test -p kalq-plugins -- --nocapture to print the 1M-row comparison.
ADR's 1–3 ns/row is an optimized research measurement, not a dev-build threshold.
