# iOS port notes

Requests and observations for the core crates (owned by the Rust rewrite on
`claude/exciting-edison-17tcc9`). The iOS port does not edit those crates; the
logic below currently lives in private modules of `rust/crates/artisan-ffi` and
should move into the core crates once they provide it, after which artisan-ffi
only maps types.

| Needed by iOS | Status |
|---|---|
| Smoothing, RoR | Delegates to `artisan-signal` (`smooth_list`, `compute_deltas`, `poly_ror`) |
| Phases, DTR, TP, AUC, weight loss | Delegates to `artisan-profile` (`computed_with`); phase durations/percent computed from event times in `analysis.rs` |
| CSV import/export | Delegates to `artisan-profile` (`from_artisan_csv`, `to_artisan_csv`) |
| °C/°F conversion | Delegates to `artisan-units` |
| Roast simulator | Synthetic curve in `artisan-ffi/src/simulator.rs`, replayed by `artisan_devices::simulator::Simulator` |
| Acaia / BlueDOT / Kaleido codecs | Placeholder in `artisan-ffi/src/protocols/`; will map `artisan-ble` when it lands |
| Live recording | Minimal store in `artisan-ffi/src/recorder.rs`; will switch to `artisan-recorder` when it lands |

Findings for the core crates:

- `artisan_signal::compute_deltas` treats a missing BT (`None`) as 0.0, so RoR spikes next to dropouts.
- `compute_deltas` takes its window in samples; the iOS settings use seconds, so artisan-ffi converts with the mean sampling interval.
- `ComputedInfo` rounds values (AUC to an integer); the core default AUC base is 110 °C while the FFI documents 100 °C / 212 °F and passes it explicitly.
- `artisan-ble` should take the characteristic with the bytes; `DeviceProtocol.feed` will gain a characteristic argument then (FFI API change).

Core API wishes:

- `Profile::from_bytes(&[u8], Format)` / `to_bytes` so callers need not go through files.
- A builder to create a profile from `timex/temp1/temp2/timeindex` plus metadata.
