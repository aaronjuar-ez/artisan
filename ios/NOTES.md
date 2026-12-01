# iOS port notes

Requests and observations for the core crates (owned by the Rust rewrite on
`claude/exciting-edison-17tcc9`). The iOS port does not edit those crates; the
logic below currently lives in private modules of `rust/crates/artisan-ffi` and
should move into the core crates once they provide it, after which artisan-ffi
only maps types.

| Needed by iOS | Lives now in | Should move to |
|---|---|---|
| Moving-average smoothing, RoR over a time window | `artisan-ffi/src/analysis.rs` | `artisan-signal` |
| Phases, DTR, TP, AUC, weight loss | `artisan-ffi/src/analysis.rs` | `artisan-profile` (computed statistics) |
| CSV import/export | `artisan-ffi/src/csv.rs` | `artisan-profile` (CSV, in progress) |
| °C/°F conversion | `artisan-ffi/src/lib.rs` | `artisan-units` |
| Roast simulator | `artisan-ffi/src/simulator.rs` | `artisan-devices` (simulator) |
| Acaia / BlueDOT / Kaleido byte protocols | `artisan-ffi/src/protocols/` | `artisan-devices` |
| Profile construction from samples (recorder) | `artisan-ffi/src/recorder.rs` | `artisan-profile` (builder API) |

Core API wishes:

- `Profile::from_bytes(&[u8], Format)` / `to_bytes` so callers need not go through files.
- A builder to create a profile from `timex/temp1/temp2/timeindex` plus metadata.
