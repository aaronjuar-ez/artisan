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
| Bluetooth codecs (Acaia, BlueDOT, ColorTrack, Santoker R, Lebrew) | Delegates to `artisan-ble`; `artisan-ffi/src/protocols/` maps types and UUID strings. The Live screen lists thermometers and scales only: colour meters (ColorTrack, Lebrew) need a colour readout and, for Lebrew, a measure action (follow-up). Kaleido/Mugma (TCP/WebSocket) are not exposed yet |
| Live recording | Delegates to `artisan-recorder` (input filters, smoothing, live RoR, profile) fed with `push_sample` on the app's clock. Auto CHARGE/TP/DRY/FCs/DROP detection is off: the UI marks events; surfacing auto events through the FFI is a follow-up |

Findings for the core crates:

- `artisan_signal::compute_deltas` treats a missing BT (`None`) as 0.0, as Python's `computeDeltas` does; callers must clean the curve first. `analysis.rs` fills short gaps (`fill_gaps`), median-filters dropouts and applies Artisan's RoR limits (regression test `dropouts_do_not_spike_ror`).
- `compute_deltas` takes its window in samples; the iOS settings use seconds, so artisan-ffi converts with the mean sampling interval.
- `ComputedInfo` rounds values (AUC to an integer, in Celsius degree-minutes). The core's AUC base default is now 100 °C / 212 °F, matching the FFI.

Core API wishes:

- `Profile::from_bytes(&[u8], Format)` / `to_bytes` so callers need not go through files.
- A builder to create a profile from `timex/temp1/temp2/timeindex` plus metadata.
- `artisan-ble` Lebrew: the pending buffer is now capped (`lebrew::MAX_PENDING`) and `on_connected` starts measuring, so a colour readout is the only missing piece for colour meters.
