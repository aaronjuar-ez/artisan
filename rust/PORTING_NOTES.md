# Porting notes

Places where the Rust port knowingly differs from the Python code, or where it
copies Python behaviour that looks wrong. Each entry should be checked upstream.

## Devices (artisan-devices)

- **Hottop safety fan (likely Python bug, mirrored).** The safety cut-off sets
  the main fan to 10, which the wire encoding treats as 10%, not full speed.
  The Python test pins 10. 100 was probably intended.
- **Hottop fan scaled twice (likely Python bug, mirrored).** With no fan value
  set, the current fan reading (already on the 0-10 wire scale) is divided by 10
  again, so a reading of 6 is sent back as 1.
- **Hottop send interval (deliberate change).** Python never updates
  `_last_write`, so control frames go out on every status frame. Rust honours
  `SEND_INTERVAL`.
- **Hottop take_control (deliberate change).** Refused while BT has never been
  read. Python allows it.
- **Hottop resync (deliberate change).** On a bad checksum Rust skips one byte,
  not 36.
- **Simulator extra channels (mirrored).** `read_extra` returns
  `(temp2, temp1)`, the reverse of `read`.

## GUI (artisan-gui)

- Bundles Liberation Sans and Mono (OFL-1.1, Arial-metric, derived from Arimo),
  now in `artisan-ui/assets/fonts`
- RoR now uses artisan-signal's `compute_deltas` with Artisan's default settings.
- RoR is drawn in a band below the temperatures with its own labels. egui_plot
  has no independent second y-axis.

## Units (artisan-units)

Verified against 17,320 generated Python reference cases. Known differences:

- `to_bool` does not `eval()` strings. Expressions like `"2>1"` give false.
- `to_int` saturates at i64. Underscores and non-ASCII digits are rejected.
- Inputs where Python raises (NaN, zero base, out-of-range index) return a
  neutral value (`"00:00"`, `0`, `None`) instead.
- `timearray2index` returns `Option<usize>` instead of -1.
- `natsort` uses ASCII digits and `to_lowercase` rather than `casefold`.

## Signal (artisan-signal)

Checked against 107 numpy/scipy reference cases at 1e-9 relative tolerance
(`tests/fixtures/reference.json`). Known differences:

- `smooth_list` drops the `fromIndex`/`toIndex` range. No caller uses it, and
  in Python any `fromIndex > 0` raises.
- `smooth_slice`, optimal path (mirrored Python quirk): smoothing uses the
  un-median-filtered input, so `filter_dropouts` only matters when
  `window_len <= 2`.
- Decay smoothing with zero total weight returns NaN. Python raises
  ZeroDivisionError.
- The symbolic delta closure cannot fail. The caller must make it total.

## Modbus (artisan-modbus)

Tested against an in-process tokio-modbus TCP server. Known differences:

- UDP and serial ASCII return `Unsupported`: tokio-modbus has no client for
  them. RTU is behind the `rtu` feature and untested without hardware.
- Writes wait for the device and report errors. Python fires and forgets.
- Optional byte-order setting added. The default (big-endian) matches pymodbus.
- Mirrored: a failed block read abandons the rest of the optimizer pass, and
  a signed register holding 0xFFFF (-1) reads as "no value".

## Profile (artisan-profile)

- CSV export matches `src/test/data/profile1.csv` except for 6 Time2 cells such
  as `02:60`. That file predates the Python fix for issue #2233 (commit
  98fac1d), and the Rust output (`03:00`) follows the fixed code.
- Computed info reproduces 50 stored values in profile1.alog exactly. Not
  reproduced: `fcs_ror` (needs the live RoR series), energy/CO2, background
  profile (`bbp_*`) and `det`/`dbt`.
- AUC settings are not stored in profiles. Pass them with `ComputedOptions`.
- `Profile::computed()` uses the AUC settings stored in the profile's
  `computed` dict when present, so it reproduces the saved AUC.

## Roast statistics (artisan-profile `stats`, artisan-gui `stats`)

Phase bar text (`writestatistics`) and summary lines (`statsSummary`), checked against
the Python code run on profile1.alog and modified copies (`tests/gen_stats_reference.py`,
15 bar and 8 summary cases, exact strings and 1e-9 numbers). The statistics line under the
chart (`writecharacteristics`, modes 0 and 1) is checked by `tests/gen_statistics_line_reference.py`
and `tests/statistics_line_reference.rs`: 44 cases, 39 with a line and 5 with none, 5 of them
with a background for CM.

Scope. Ported: phase times and shares, phase rises and rates, the AUC line, and the
Drying, Maillard and Finishing lines. Ported too: the statistics line for `statisticsmode`
0 (MET, RoR, AUC, CM, FC) and 1 (date, beans, total time, weight, weight loss, volume
increase, colours), as `artisan_profile::stats::statistics_line`. The statistics
line for modes 2 and 3 (energy and CO2) is in artisan-roast-properties
(`energy_statistics_line`), since it needs the energy calculation. Not ported: the other summary types (title,
date, roaster, weights, density, cupping, BBP and so on: codes 1 to 15, 17 to 27,
31 to 36), right-to-left layout, and the phase fills (geometry, drawn by the GUI).

- **Cool-phase rate label is always empty (likely Python bug, mirrored).** The rates
  block of `writestatistics` never assigns `st4`, so the label under COOL is `''`.
  The cool phase rise and rate never show.
- **AUC line says `C*min` in Fahrenheit (likely Python bug, mirrored).** The summary
  (`buildStat` 16) and the mode-0 line hard-code `C*min` for any unit.
- **Dry-phase RoR with CHARGE unset and greens_temp > 0 (mirrored quirk).** `RoR`
  divides by `timex[timeindex[0]]`, which is `timex[-1]` when CHARGE is unset, so the
  dry rate is a meaningless number. The bar hides the dry label without CHARGE, so this
  only reaches the stored `dry_phase_ror`. Rust matches it through `at()`'s negative
  index.
- **AUC base type.** `profile1.alog` stores `AUCbase` as float 148.0, but the current
  code (`main.py` `computedProfileInformation`) stores `float2float(x, 0)`, an int.
  Rust prints the int, which is what the app writes today.
- **Phase share rounding.** The bar prints unrounded shares with one decimal (or none
  when `percent_decimals` is 0). The summary rounds to whole percent, as Artisan does.
- **Rates in the bar use unrounded `RoR()`.** The stored `computed` values are rounded
  to one decimal; the bar is not.
- **Deviation: RoR always reads BT.** Python reads ET when the BT curve is hidden and
  the ET curve is shown (`BTcurve` false). The stats settings do not carry that yet.
- **Deviation: GUI summary is not cut to 30 characters.** `statsmaxchrperline` cuts
  Artisan's box. The GUI column is wider, so the lines are shown whole.
- **Deviation: GUI summary shows four lines, not Artisan's default set.** The default
  `summarystatstypes` includes many items that are not ported (see Scope).

The statistics line (`writecharacteristics`, modes 0 and 1, left to right only):

- **AUC on the line is the BT area (mirrored).** canvas.py:15813 does
  `_,_,tsb,_ = self.aw.ts(tp=TP_index)`, which takes index 2 of `profileAUC`'s return
  (main.py:24399), the BT area. The stored `computed['AUC']` (main.py:16660) is the same
  value. The label says `AUC=` but it is not the ET area.
- **`ts(tp=...)` treats TP index 0 as not given (mirrored).** main.py:24357 is `if tp:`.
  When findTPint finds no TP and returns 0, an AUC that starts at TP searches the TP again.
  `Roast::ts_at` copies this.
- **The FC period loses its first character (likely bug, mirrored).** canvas.py:15806 and
  15808 take `stringfromseconds(...)[1:]` with the default leading zero, so `01:39` shows
  `1:39` and `10:17` shows `0:17`. The Rust text is built the same way.
- **RoR reads DROP even when DROP is unset (mirrored).** canvas.py:15812 indexes
  `temp2[timeindex[6]]` and `timex[timeindex[6]]`, so with no DROP it reads index 0 and gives
  a negative rate (`RoR=-3.4C/min` in the reference case `m0_no_drop`). The divisor is 0
  only when DROP and CHARGE share a timestamp; then Python raises ZeroDivisionError and no
  line is written.
- **MET runs to the end without DROP (mirrored).** canvas.py:15793 uses `temp1[TP:]` when
  there is no DROP. MET is left out when the maximum is not above 0 (canvas.py:15840), and
  `LCDdecimalplaces` picks `%.1f` or `%.0f` (canvas.py:15799). The Arabic branch is skipped.
- **CM shows `––` for a missing value and is left out only when both are missing
  (canvas.py:15820, 15843).** With no background, `curveSimilarity` gives `(None, None)`
  (main.py `curveSimilarity`), so the line has no CM part.
- **Total time runs to the last sample without DROP (canvas.py:15852).** `timex[-1]` is
  used when DROP is 0. A DROP before CHARGE gives a negative total, which is then left out
  (`> 0` test).
- **Weight loss is `-0.0%` when roasted weight exceeds green (likely bug, mirrored).**
  canvas.py:15887 prints `-1*float2float(weight_loss(...))`. `weight_loss` gives `0.0`
  (main.py:25726), and `-1*0.0` prints `-0.0`. With `percent_decimals` 0, `float2float`
  returns an int (util.py:754), so the same case prints `0%`.
- **Colours lose trailing zeros of the number itself (likely bug, mirrored).**
  `float2str` (util.py:767-768) is `f'{n}'.rstrip('0').rstrip('.')`, so the int colour 40
  prints `4` and 100 prints `1`. A float 40.0 prints `40`. The Rust port follows the stored
  type (`Value::Int` or `Value::Float`). Whole colour alone shows nothing (canvas.py:15890
  and 15892 are the left-to-right `if`/`elif`).
- **Date and time (mode 1).** canvas.py:15850 uses `roastdate.time().toString()[:-3]`
  and omits `00:00` (canvas.py:15877, left-to-right). The date uses `QLocale().dateFormat(ShortFormat)`,
  which depends on the locale; the port uses the English short format `M/d/yy`. The zone is
  the local time at `roastepoch` (main.py:15981). `roasttzoffset` is not used on load (the
  comment at canvas.py:1244 says so), so the Rust port takes the zone's offset as an input.
  The GUI gives the local zone at roastepoch (chrono `Local`).
- **No `roastepoch`, no line (deviation).** main.py:15981 sets `roastdate` only when the
  profile has `roastepoch`. Otherwise Python keeps the date from the last roast or the
  session, which the file cannot give. The port returns no line.
- **Exceptions leave no line (mirrored).** A Python exception inside `writecharacteristics`
  is caught at canvas.py:16027, which logs it, and `set_xlabel` is not called, so the chart
  keeps its old text. The port returns `None`.
- **Statistics off or no CHARGE shows the default xlabel (canvas.py:16022).** That is not a
  statistics line, so the port returns `None`.
- **Default mode is 1 (canvas.py:651).** The GUI shows mode 1 and needs no background.
- **Deviation: the alarm TP is not used.** profileAUC prefers `TPalarmtimeindex` (runtime
  state, main.py:24350 area) over the searched TP. The port always searches.
- **Deviation: the GUI passes no background.** The app shows Python's default mode 1, which
  needs none; it has no mode setting yet, so mode 0 (with CM) is not reachable from the GUI.
- The line is drawn under the phase strip when Stats is on (`docs/statistics_line.png`).

## PID (artisan-pid)

Checked against traces from the original pid.py and the extracted
pid_control.py ramp/soak code, to 1e-9. Known differences:

- The control callback is the return value of `update()`. Time is passed in.
- `PID::new` panics on a sampling rate <= 0. Python failed later.
- Not ported: background-follow lookahead, external/TC4 dispatch, and UI-level
  segment editing.
- The Python test comment says the time threshold is 0.2 s. The code uses
  0.05 s, and the port follows the code.

## Importers (artisan-importers)

Giesen, Loring, Petroncini, Rubasse, RoastLog and RoastPATH, compared with the
unmodified Python importers on synthetic fixtures. Cropster, Stronghold and ROEST
were ported later (see their sections). Python bugs kept on purpose because they change output:

- **Loring sampling interval.** `(... ) / i+1` binds `+1` after the division,
  so 6 s samples report 32.
- **RoastPATH note events never appear.** Python appends the whole note list
  instead of extending, so the `'Timestamp' in` check never matches.
- **Loring burner events.** The fraction burner/100 is rounded to 0 or 1
  instead of a percent.

### Stronghold and ROEST importers (artisan-importers)

`stronghold.rs` ports `extractProfileStrongholdXLSX` and `roest.rs` ports
`extractProfileRoestCSV` only (the network functions are not ported). Both are
checked against the unmodified Python extractors (`tests/fixtures/tools/harness.py`)
on the 9 Stronghold and 2 ROEST samples, and on edge cases from
`tools/make_fixtures.py`. Key order and values must match. Python bugs mirrored on
purpose:

- **Stronghold missing-ET branch writes temp2 (dead code, mirrored).**
  stronghold.py:119 sets `temp2` where `temp1` is meant. Every layout has an ET
  column, so the branch never runs on real files.
- **Stronghold `etypes[0]` is overwritten.** stronghold.py:166-167 sets it to
  `<alt_etypes[1]>HS`, so the sanity list gives `DrumHS`.
- **Stronghold drops rows whose Time is not text.** stronghold.py:93 runs
  `stringtoseconds(str(value))`. A numeric or time-formatted cell becomes a string
  with no `mm:ss` or `hhhmm` form, so the row is skipped.
- **Stronghold IT/DT conversion is unguarded.** stronghold.py:129 and 133 call
  `float()` outside the per-row try. An empty cell fails the whole import, while
  a bad Time only skips its row.
- **Stronghold S8X/S9X size is int 0.** stronghold.py:76 is commented out, so
  `roastersize` stays at the initial `0`.
- **Stronghold first control value of -1 is no event.** stronghold.py:153
  starts `last_value` at -1.
- **Stronghold unknown header width.** The 9/10/12/13 dispatch has no `else`
  (stronghold.py:55-78). The profile then has only `roastertype` and
  `roasterheating`.
- **ROEST drum flip-back.** roest.py:355-370: the last drum event is removed, then
  the heater state is reset (362-363, where the drum state is meant), then a new
  drum event is appended anyway.
- **ROEST missing "Drum temp" column.** roest.py:271 appends the -1 to `extra2`
  (inlet) instead of `extra1`. The two lists then differ in length, which
  Artisan may not expect.
- **ROEST unguarded numbers.** The temperature, Power, Fan, RPM and Exhaust/Target
  reads (roest.py:244, 249, 269, 274, 279, 284, 289, 303, 308, 314) are not in a
  try. A bad or empty value fails the whole import. The event lines (325, 352,
  378) are guarded, but they read the same columns. A missing Event column
  raises KeyError (lines 258, 262).
- **ROEST row width.** `zip(..., strict=True)` at line 233 fails the whole import
  on a row of another width.
- **ROEST title regex.** roest.py:173 leaves `.csv` unescaped and `re.match`
  anchors only at the start. A batch name with a `-` in it gets no title and no
  `roastbatchnr`.
- **ROEST heater value uses the external mapping, fan and drum do not.** Heater
  is `eventsExternal2InternalValue(round(v))` (roest.py:392). Fan and drum are
  `v/10 + 1` (340, 366).
- **ROEST CHARGE with no data rows.** The init at roest.py:229 leaves CHARGE at
  -1, which is written as-is.

Allowed differences (see `lib.rs`): Stronghold integer cells come out as floats
(calamine), and an ET/BT date cell is its Excel serial (Python gives a datetime).
ROEST skips blank CSV lines, where Python fails. Stronghold needs no flavor
labels, so there is no `*_with_flavors` variant.

## Bluetooth (artisan-ble)

Pure, synchronous codecs with no Bluetooth stack (also used by the iOS app):
Acaia, BlueDOT, ColorTrack, Santoker R, LeBrew, plus the Mugma (TCP text) and
Kaleido (WebSocket text) message codecs.

- **Kaleido `create_msg` (likely Python bug, mirrored).** Float variables
  are sent with `.0f` and int variables with one decimal, the opposite of the
  comments. So a set point of 200.5 goes out as `TS 200`.
- **Acaia `get_repeatability` (likely Python bug, mirrored).** It returns
  `readability`.
- **BlueDOT connect hook (host note).** Python's `_connect` never calls
  `on_connect` for devices matched by name only (service None). Rust hosts
  should call `on_connected` regardless.
- Not ported: Santoker Cube BLE, Ikawa (protobuf).

## Review fixes

- CSV import reads columns by position. Python keys rows by column name, so a
  repeated name (an extra device named `ET`, or two devices sharing
  `Extra 1`) overwrote readings. `src/test/data/profile1.csv` has this shape:
  its header repeats `ET`.
- JSON numbers round-trip bit-exactly (serde_json `float_roundtrip`).
- The `.alog` parser limits nesting to 200 levels and returns an error
  instead of overflowing the stack.

## Recorder (artisan-recorder)

Live sampling, filtering and auto-event engine. Replaying profile1.json, auto
CHARGE, TP and DROP land on 834, 884 and 1451, the same as the Python logic
on the same readings. About 3000 BTbreak cases match a numpy reference.
External readings can be fed with `push_sample` (used by the iOS app).

- **Drop-spikes filter never fires (Python bug, mirrored).** canvas.py:4347
  tests `(pRoR + limit) < RoR < (pRoR - limit)`, which is never true for a
  positive limit. The intent was probably `abs(RoR - pRoR) > limit`. A test
  pins the current behaviour.
- **Unset CHARGE in phase LCDs (Python quirk, mirrored).** `if timeindex[0]:`
  treats -1 as set, so an unset CHARGE reads `timex[-1]`.
- Math expressions (ETfunction, BTfunction, DeltaETfunction,
  DeltaBTfunction and the extra-device formulas) are evaluated per sample
  through `artisan-mathexpr` and checked against Python at 1e-9
  (`tests/math_reference.rs`).
- Not ported yet: polyfit RoR, PID/alarms
  integration, background profile, projections, quantifiers.
- `ProfileMath` evaluates a formula over a stored profile as
  `eval_math_expression_RT` does when the redraw applies DeltaETfunction and
  DeltaBTfunction (120 cases checked against Python at 1e-9). Python quirk,
  mirrored: only `x` is bound to the raw delta. `R1`/`R2` read the canvas's
  last live RoR, so a formula written as `R2 * 1.1` ignores the delta
  offline; use `x`.
- Extra devices share the main sample time (Python keeps one per device).
- **Offline virtual-device recompute (mirrored).** `recompute_virtual_devices` ports
  `calcVirtualdevices(update=True)` in main.py, which `setProfile` runs after a C/F change.
  It checks against Python's method (extracted by ast) on `profile1.alog` in 11 scenarios
  (`tests/virtual_reference.rs`, 1e-9). Devices run in order, so a device sees earlier devices'
  new curves, expression 2 sees expression 1, and later devices keep their stored curves.
  The caller converts the temperatures first. Python converts them before the call, and the
  function does not. Mirrored Python behaviour:
  - **ET dropout not propagated (Python bug, mirrored).** canvas.py's `eval_math_expression`
    leaves `Y1` (and `t`, `b`) out of the -1 check, so `Y1 * 2 + 100` gives 98 at an ET
    dropout instead of -1. `Y2` does propagate.
  - **Self reference gives -1 everywhere.** A device's curve is reset to -1 before its formula
    runs, so `Y3` in device 0's expression 1 is -1 at every sample.
  - **Device 50 (dummy) is computed too** (`xd in {25, 50}`). The live recorder treats only 25
    as virtual.
  - **IndexError stops the loop.** A missing time array, formula entry or curve entry ends
    the loop there and the call returns False. Devices after it keep their stored curves.
  - **R1/R2 are -1 offline.** The profile stores no delta arrays.

## Alarms (artisan-alarms)

The evaluation engine is replayed against the real canvas.py alarm loop on
400 random multi-tick cases. `.alrm` output is byte-identical to Python's.

- The engine returns actions instead of performing them. Clamping, button
  ranges and silent-alarm checks are the caller's job.
- Mirrored Python behaviour: an alarm with offset 0 never fires on time; time
  and temperature criteria are OR'd; an IndexError aborts the rest of the tick.
- **Source mapping (comment vs code, mirrored).** The comment on
  `alarmsource` says extra source 4 reads `extratemp2[1]`. The code reads
  `extratemp1[1]`, and the port follows the code.

## Aillio (artisan-aillio)

R1 and R2 protocol codecs plus drivers over a `UsbLink` trait. A `rusb`
implementation sits behind the `usb` feature; it type-checks but has not
been run (no hardware or libusb here).

- No worker thread: the caller drives `poll()`. Python's `time.sleep`
  pacing is dropped.
- Before the first valid frame, readings are `None` (Python returned 0).
- Out-of-range JSON commands and wrong-state actions return errors. Python
  ignored them or only printed a message.

## Events (artisan-events)

Special events, buttons, sliders, quantifiers and .apal palettes. Quantifier
grids, digitize, quantifier runs, clustering and calcEventValue are compared
exactly with the real main.py/canvas.py methods (Qt stubbed).

- **clusterEvents unit mismatch (likely Python bug, mirrored).** The gap is
  measured in sample indices but compared with a minimum span in seconds.
- **paletteValid (Python bug, not mirrored).** It never checks column 22
  and checks column 23 twice. The Rust loader validates every column.
- Action execution (serial, Modbus, IO, Hottop and so on) is not ported:
  buttons and sliders return the command to run.

## Toolchain

`rust/rust-toolchain.toml` pins Rust 1.100.1 so local and CI clippy agree.
Newer stable releases add lints that broke CI.
- **Default AUC base is 100 °C, not 110.** canvas.py stores 212 °F and
  converts it with `fromFtoCstrict`, which gives exactly 100 °C. Its comment
  says "212F/110C", which is wrong. (The iOS port spotted this.)

## Serial devices (artisan-serial-devices)

TC4 and its extra channels, Fuji PXG4/PXR/PXF, Delta DTA, the CENTER
302/303/306/309 families, Omega HH806AU/HH802U/HH506RA, Amprobe TMD-56,
Mastech MS6514, Apollo DT301, Voltcraft PL-125, Behmor and Extech 755.
Fuji and DTA frames match golden output from the real Python code.

- **MS6514 status cases 10 and 138 (likely Python bug, mirrored).** They
  read values that Python has just overwritten.
- **Fuji CRC (deliberate change).** Python drops a zero CRC low byte and
  sends one byte. Rust always sends two. The SETRS golden fixture excludes
  such frames: `gen_fuji_rs_reference.py` stops if Python would send one.
- **Fuji ramp/soak `SETRS` (ported; `fuji_rampsoak.rs`).** Golden tests
  (`tests/fuji_rampsoak.rs`, 40 commands, 165 frames from
  `tests/fixtures/fuji_rampsoak.json`) match the frames `replaysetrs` sends,
  byte for byte and in order. Python quirks, mirrored as written:
  - **Segment count check (likely Python bug, mirrored).** `not n%4 or n > 16`
    (PXG4) and `not n%4 or n > 8` (PXR) reject every multiple of four, so the
    four-segment example in the Python comment is an error. The check runs on
    the first row with three fields.
  - **Padding is never sent (Python bug, mirrored).** The command is padded to
    four segments, but the write loop covers only the first `n` rows. Padding
    errors (a last segment with no `::`, or no segment at all) still stop the
    command.
  - **Other field counts stop the command.** Python's `else` belongs to the
    three-field test, so a row with another count reports `replaysetrs()` and
    returns. The rows before it were already written and are sent, but ramp/soak
    is not switched on.
  - **PXF rows are ignored (Python bug, mirrored).** Python has branches for
    controllers 0 and 1 only. A three-field PXF row writes nothing, and ramp/soak
    is still switched on at register 42082.
  - **Changed-only writes.** A segment is written only when its SV, ramp or soak
    differs from the cached values, which start at Python's defaults. All three
    values are then written. A failed write is not retried, because the cache
    was updated first. Python's `getsegment` read-back is not ported.
  - **Not written.** Like Python, `replaysetrs` does not set the pattern, mode
    or time-unit registers (41561/41083, 41081, 41562). The controller must
    already be set up for the segments.
  - **Failed writes are reported, not fatal (as Python).** A segment without an
    8-byte reply reports "Segment values could not be written into PID" and
    the command goes on. The length is checked, not the CRC, as in Python.
  - **Differences.** A value the controller cannot take is an error: a NaN or
    infinite SV (Python raises ValueError or OverflowError), a negative value
    (Python's `dec2HexRaw` never terminates), or a value above 65535 (Python
    sends a longer frame). Numbers use Rust parsing, so `1_000` is rejected
    where Python accepts it. The Modbus path (`useModbusPort`) is not ported.
    The three writes are paused 110 ms, as Python does between the first two.
- **Failed reads (deliberate change).** Fuji and DTA return `None`. Python
  returned -0.1 or the last value.
- Serial line settings (7E1/8E1/8O1) come from `line_settings(id)`, and
  `LineSettings::serial_settings(port)` turns them into a full
  `SerialSettings` (data bits, parity, stop bits, flow control, timeout).
  Mark/space parity is config-only: the serialport crate can't set it.
- Fuji and Delta DTA open via `device_for_id_with(id, transport, &DeviceOptions)`
  with station numbers (defaults as Python's controlETpid/readBTpid). Reading
  BT from the other controller type, which Python allows, is not ported.
- `Transport::reset_input_buffer/reset_output_buffer` are called where Python
  calls them. `available_ports()` lists serial ports for a device picker.

## Settings (artisan-settings)

Reads and writes QSettings INI (`.aset`) and `.athm` themes byte-exactly. It
was checked against Qt 6.12 output: 500 random strings, 300 keys, 3,021
doubles, typed variants and nested groups. The toX coercions match
util.py.

- `AppSettings` types the main groups. Extra devices, sliders, quantifiers,
  default buttons, batch and grid stay as raw keys, and are preserved on save.
- Python's load-time clamping (sampling rate, axes) is not applied yet.
- The shipped `roest_200.aset` and `.athm` files are not in Qt's sorted key
  order (and `Default.athm` repeats `[Axis]`). They round-trip by content,
  not by bytes.

## Artisan Plus (artisan-plus)

Client for the artisan.plus service: authentication, roast record mapping,
sync cache and decisions, upload queue (JSON instead of sqlite), plus the
blend, stock and weight models. 203 tests run against a local scripted HTTP
server.

Python bugs mirrored on purpose (each changes what is synced or shown):

- **Missing comma in `plus/roast.py:474`.** In
  `sync_record_zero_supressed_attributes_unsynced`, `'roasterheating'` has no
  trailing comma, so Python joins it with `'BTU_ELEC'` into the single name
  `'roasterheatingBTU_ELEC'`. Neither field is zero-suppressed as intended.
- **Typo in `plus/stock.py:653`.** It checks `'variatals'`, so varietals are
  never rendered.
- **`decodeLocal` mojibake.** Non-ASCII text in a `str` input is decoded as
  Latin-1 (é becomes Ã©).

Not ported: `getBlends` (the stock-to-blend builder), the GUI controller and
dialogs, and translations. The OS keychain is behind a trait, with only an
in-memory store so far.

## S7 (artisan-s7)

Siemens S7 client with no C library: ISO-on-TCP/COTP, setup communication,
and Read/Write Var, tested against an in-process mock PLC. Python test
vectors are ported.

- **Not verified against a real PLC.** The COTP TSAPs (local 0x0100,
  remote 0x0100 + rack*0x20 + slot) and transport sizes are assumptions to
  check on an S7-300/1200/1500.
- No CPU-state (SZL) check. After a comm error the port reconnects, where
  Python kept the socket open while the CPU reported Run.
- Mirrored: area index 0 reads as disabled, and a failed bit read in
  `read_inputs` yields 0.0.

## Fixes from the iOS port review

- **LeBrew connect (port bug, fixed).** `on_connected` now sends the
  start-measuring writes, as Python's `connected_handler` does. Added
  `Lebrew::start_measuring` / `stop_measuring`.
- **LeBrew buffer (robustness, fixed).** Unterminated input is dropped past
  1 KiB instead of growing without limit.
- **Recorder deltas.** A channel that has never had a reading (ET on a
  BT-only device) reports `delta = None` instead of the seeded 0.0.
  Dropouts on a real channel still repeat the last rate, as in Python.

## Comparator (artisan-comparator)

Roast comparator model: up to 10 profiles, conversion to a common C/F mode,
alignment on CHARGE, TP, DRY, FCs or DROP, smoothing and RoR via
artisan-signal, phase rows, auto axis limits and tooltips.

- Smoothing and RoR rely on artisan-signal's numpy/scipy-checked code, but
  the comparator's composed curves are not cross-checked against a Python
  run. Alignment and phase math were checked by hand.
- Not ported: extra-device curves, RoR math expressions, and Qt-locale
  date rendering (dates show as ISO).

## MQTT and WebSocket (artisan-mqtt)

MQTT input device (rumqttc) and Artisan's WebSocket device (tungstenite),
tested against in-process rumqttd and WebSocket servers.

- MQTT v3.1.1 only. v3.1, v5 and MQTT-over-WebSockets return `Unsupported`.
  TLS uses rustls roots and is untested. `connect_timeout` is stored but not
  applied.
- The JMESPath subset covers fields, quoted fields, sub-expressions and
  indexes. Other expressions act as "no selector", as when Python fails to
  compile one.
- Incoming NaN/Infinity JSON is ignored (serde_json rejects it). Python
  accepts it.
- `publish` needs `start()` first and returns `NotConnected`. Python
  auto-starts and drops silently.
- WebSocket push messages come back as `PushAction`s for the app to apply.
  Malformed lines are skipped (Python tears the connection down).

- Math formulas: the Device panel edits ETfunction, BTfunction,
  DeltaETfunction and DeltaBTfunction, stored under Artisan's own settings
  keys so an Artisan settings file carries them over. New roasts record with
  them; the loaded profile's RoR is redrawn with DeltaBTfunction at once.
  Only `x` holds the raw delta offline (see the Recorder notes).
- Path fields leave room for their buttons. With an unbounded width they
  pushed Load off the panel and widened every row below them.

## GUI live recording (artisan-gui)

Device picker (simulator or serial meter), ON/START and event buttons,
live chart and readouts, .apal palette sliders and buttons that record
special events, .alrm alarms (inline messages, Mark actions), .alog save,
and preferences in the platform config dir. Serial reads run on a worker
thread.

- The top bar has two rows: 11 control buttons don't fit in one at 13px.
- Only Mark alarm actions and palette recording are executed. Slider,
  button, START/OFF and call-program actions show their message only.
- Serial transport is fixed at 8N1. Fuji and Delta (which need a station
  number) can't be chosen yet.
- Special events are saved but not drawn on the chart yet.
- Chart fixes, found by running the app under Xvfb: lines no longer bridge
  gaps (RoR after CHARGE drew a wedge), close event labels are stacked, and
  the time axis has whole-minute ticks. Screenshot: `docs/gui.png`.

## Background profile (artisan-background)

Load, smoothing and RoR, lookups, alignment, moves, ET/BT projections, event
playback and background-follow setpoints. Checked against the real canvas.py
and pid_control.py methods (extracted by AST, Qt stubbed) on hundreds of
seeded cases (`tests/fixtures/background_parity.json`).

- Python quirks kept: the quadratic ET projection uses the ET span in the
  numerator but BT spans in its checks; the last interpolation segment
  returns the right-hand sample; `max(-L, min(L, NaN))` gives L.
- The etype check `str(a == str(b))` in Python is always truthy. It is ported
  as always true.
- Not ported: delta projections, between-batch protocol (bbp), background
  unit conversion, and manual PID/ramp-soak SV (follow mode only).
- Background DROP replay (`playbackdrop`, canvas.py:6128) is ported as
  `ReplayState::playback_drop`, returning `Option<PlaybackDrop>`. It runs after
  each new sample while `backgroundPlaybackDROP` is on (`playbackdropmode(n)`),
  whether or not event playback is on (canvas.py:5151-5155). Guards: recording,
  CHARGE set, foreground DROP not set, background DROP index > 0, more than 4 min
  (240 s, `playbackdrop_min_roasttime`) between CHARGE and the newest sample.
  `replayDropType` 0 compares the background DROP time with the newest sample;
  1 and 2 compare the background BT or ET at its DROP with the last reading, once
  the turning point is found. A DROP fires once per roast (`drop_done`). Parity:
  264 seeded cases in `playback_drop` of the fixture (14 categories), and
  `live.rs` session tests for the time type, the 4 min wait, the off switch and
  a missing background.
- Python quirks, mirrored:
  - The TP index counts as unset when it is 0 (`self.TPalarmtimeindex and ...`,
    canvas.py:6134 and 6136), though 0 is a valid index.
  - A DROP that fires sets `autoDropIdx = len(timex) - 2` (canvas.py:6138), the
    sample before the newest one, and `markDrop` places the DROP there (canvas.py:
    15013). The recorder has no index-based DROP, so the port marks the newest
    sample, as the DROP command does. Deviation: the DROP is one sample later than
    Python's. The port keeps Python's index in `PlaybackDrop::index`.
  - A missing reading (`ctemp[-1] is None`, canvas.py:6134) or a missing
    background value makes the check fail, as the Python exception does.
- Not ported: the DROP side effects of `markDrop` (sound, PLUS upload, PID off
  on DROP, the Fuji follow stop). The DROP command does not do them either. The
  replay sets no message; Python shows none for this either.
- Not a difference: Python's `autoDropIdx` also holds autoDROP's pending index.
  The recorder applies an autoDROP DROP within the same sample (recorder.rs:1076),
  so the DROP guard sees it in `timeindex[6]` and the port needs no separate flag.
- Session: `playback_tick` runs the DROP check first, so it works with event
  playback off. The DROP is marked through `Op::Mark(EventMark::Drop)`, the DROP
  command's path (it needs recording and an empty DROP slot).
- Not ported: delta projections, between-batch protocol (bbp), background
  unit conversion, and manual PID/ramp-soak SV (follow mode only).

## Designer (artisan-designer)

The Python designer uses `UnivariateSpline` with the default smoothing
(s = len(x)), not an interpolant. FITPACK's `curfit` (iopt=0, s>0) is ported
from the scipy 1.18.1 sources and matches scipy to 1e-9 (157 univariate, 58
designer-shaped and 90 splrep cases, plus an end-to-end run on profile1).

- **SV command template (Python bug, mirrored).** The string lacks its `f`
  prefix, so its braces come out literally.
- Sampling step is 2 s, as canvas.py's `time_step_size`.
- Not ported: the designer UI, mouse hit-testing, special-event time carry-over.

## Roast properties (artisan-roast-properties)

Roast Properties calculations and edit handlers, batch counter, cupping
scores and presets, flavour wheel `.wg` files. Replayed against the real
Python handlers on 1,800 edit cases, 120 commit cases, about 900 batch steps
and 300 cupping cases. All 8 bundled wheels round-trip byte-exactly.

- **total_yield / total_loss unit mix (Python quirk, mirrored).** Raw
  defects weight is subtracted from gram-converted weights.
- Not ported: energy and setup tabs, the plus stock/blend selectors, scale
  and tare.

## Batch 4

### Santoker serial codec (port bug, fixed)
Python sends pymodbus' byte-swapped CRC (`compute_CRC(..).to_bytes(2, 'big')`),
so the wire carries the standard CRC-16/MODBUS low byte first. On receive,
Python checks only the second byte, the CRC's high byte. The Rust codec wrote
the CRC high byte first and checked the low byte. It now matches Python, and a
golden test pins the frame real Python produces
(`eeb5fa0204030003e8f0c3fffcffff`). The Bluetooth agent found this.

### GUI actions and special events (artisan-gui)
- Alarm actions: event buttons, sliders (clamped), START/OFF, marks and call
  program (only with "Allow external programs", off by default). PID,
  ramp/soak and SV alarm actions now drive the PID controller (see "PID in live
  recording").
  The canvas colour is not changed (DESIGN.md: no plot fill).
- Palette Artisan commands run (`button(...)`, `alarm(n,bool)`, `alarms(bool)`,
  `;` sequences). Serial, Modbus, IO and other hardware actions show
  "not supported yet".
- **Slider events (fixed during integration).** Like main.py's
  `recordsliderevent`, the stored value is the slider *position* in
  Artisan's internal event encoding, and the description is the sent value
  plus units. The first version stored the scaled value.
- Special events are drawn as monochrome markers on BT with hover text.
  Slider step lines can be toggled under the RoR band.
- Serial meters now open with their real line settings. Fuji/DTA are
  selectable with a station number, and ports can be scanned.

## Artisan commands (artisan-gui)
Parser: `crates/artisan-gui/src/command.rs` (`pieces`, `parse_one`, enum `Op`).
Runner: `LiveSession::run_artisan_command` and `run_op` in `live.rs`. Python:
`main.py` action 20, the `elif cs.startswith(...)` chain.

Supported (ported from Python's argument parsing):
- `keepON(bool)`: sets Keep ON (saved as Artisan's `KeepON`). Only `yes`,
  `true`, `t`, `1` enable it, compared without trimming, as main.py does. After
  an OFF with more than 10 samples the app presses ON again 300 ms later
  (canvas.py OffMonitorCloseDown). ON starts a fresh run, as Python's ON resets
  the canvas; autosave runs first.
- Buttons and alarms: `button(ON|START|OFF|<event>)`, `alarm(n,bool)`,
  `alarms(bool)`. `button(n,bool)` and other `button(<word>)` do nothing, with no
  message: Python only sets a button style or the last button's state, which the
  GUI does not show.
- `autoCHARGE(bool)`, `autoDROP(bool)`: set the recorder's `auto_charge` and
  `auto_drop` (and the playback copy of auto CHARGE). Messages as Python.
- `sleep(s)`: does not block the GUI. The pieces after it wait in
  `pending_commands` until the session clock passes the end of the sleep. The
  frame loop wakes for them (`wait()` is shortened, `poll_with` resumes). A
  command typed or triggered during the sleep runs after the held-back pieces.
  Negative or unreadable values are reported and do not sleep.
- `message(m)`, `popup(m[,t])`, `notify(t[,m])`: the text goes on the message
  line (`notify` as "title: message"). `popup` also sends the text to the WebLCD
  clients with its timeout when alarm popups are on for them, as `showAlarmPopup`
  does. The timeout is `int(round(float(t)))` (round half to even) for a quoted
  message and `int(t)` for an unquoted one, Python's eval and fallback paths
  (main.py:10063-10076); 0 sends no timeout key (canvas.py:4150).
- `PIDon`, `PIDoff`, `PIDtoggle` (exact names, as Python's `cs == ...` tests).
- `pidmode(n)` (0 manual, 1 ramp/soak, 2 background; other numbers do nothing),
  `pidSV(v)` and `pidSVC(v)` (Celsius, converted to the recorder's unit), both
  clamped to 0 or above and then to the SV range, `adjustSV(d)` (the number is
  truncated like Python's `int()`).
- `p-i-d(kp,ki,kd)`, `pidSource(n)` (Python counts from 0 and the PID settings
  from 1), `pidLookahead(n)`, `pidWeights(beta,gamma)` (a missing or non-number
  argument keeps the weight).
- `replayLookahead(n)`, `playbackmode(n)` (sets the replay type and the app
  playback toggle through `playback_request`), `playback(n,bool)` and
  `ramp(n,bool)` for event types 1 to 4.
- `pidDerivativeLimit(n)`, `pidILF(x)`, `pidIWP(bool)`: stored in `PidSettings`
  as `derivative_limit`, `integral_limit_factor` and `integral_windup_prevention`
  (defaults 500, 1 and true, as pid_control.py), applied to the PID and saved in
  the PID preferences as Python saves them. `pidDerivativeLimit` reads a whole
  number (any size) and clamps it to 0 or above. `pidILF` clamps to 0..1. Python's
  `1e400` is infinity, so it reads as 1; the port does the same. `pidIWP` is
  false for any word but yes/true/t/1 (case-insensitive) and never reports an error.
- `tare(n)`: `Recorder::set_tare` keeps `channel_tare` (Python
  `channel_tare_values`) and feeds it to the `T1..` formula names. `tare(1)` is ET,
  `tare(2)` BT, then two channels per extra device. The value is the median of the
  last three readings of the channel. Python's `int(n) - 1` applies, so `tare(1.9)`
  is ET. A channel with no extra device, or past the 22 Python keeps, changes
  nothing while monitoring. Without monitoring it is still reset to 0.
- `playbackdropmode(n)`: sets `replay_drop_type` and `background_playback_drop`
  in `ReplayConfig` (0 off, 1 time, 2 BT, 3 ET), with Python's messages. Other
  numbers do nothing.
- `_` in a piece reads as `lastArtisanResult`: 1 or 0 after `PIDon`, `PIDoff`,
  `PIDtoggle`; `0` before any. It is replaced piece by piece as in Python.

Not supported (say "is not supported yet" on the message line):
- Visual or window commands: `zoom`, `pan`, `center`, `visible`, `showCurve`,
  `showExtraCurve`, `showEvents`, `showBackgroundEvents`, `setCanvasColor`,
  `resetCanvasColor`, `openProperties`, `keyboard`, `palette`, `notifications`,
  `quantifier`, `loadBackground`, `moveBackground`, `clearBackground`,
  `setBatchSize`, `clamp`, `pidSVbuttons`, `upload2RoastHubs`. The
  GUI has no such windows or canvas colours (DESIGN.md).
- `slider(n,bool)`: Python sets the visibility of an event slider (or the PID
  SV slider with 5). It does not move a slider, and the GUI does not hide sliders.
- `pidRS(n)`: now supported, see "PID ramp/soak sets" and "Tares and pidRS in the app".
- `pidDerivativeFilter`, `pidIRoC`: `PidSettings` has no fields for these yet.
- `$` (the state of the pressed button) is not substituted.
- Python has no `playback(bool)`. Its global playback switch is `playbackmode(n)`.

Deviations from Python:
- Numbers are plain literals. Python `eval()`s the arguments, so `pidSV(1+1)` works
  there and is "Could not read" here.
- Unreadable arguments show "Could not read ..." on the message line. Python logs
  them and does nothing. Out-of-range values (for example `pidmode(7)`) do nothing
  in both.
- Python's "Artisan Command: ..." echo line is not shown for `tare`. `pidRS` shows it.
- `tare(n)` with n below 1 does nothing. Python passes `-1` or lower to
  `setTare`, which indexes the lists from the end (main.py:4879-4903). Not ported.
- `tare` keeps the values in memory only. Python saves `ChannelTares`
  (main.py:20901).
- `pidSource(n)` with n of 2 or more asks for extra device curves, which the
  software PID does not read here, so its process value is absent.
- `pidLookahead` with a negative value is reported, not stored. `p-i-d` gains
  below 0 are clamped to 0 by the PID settings.
- Non-finite numbers (`inf`, `nan`) do not read. Python stores `nan` in
  `pidWeights`.

Python bugs and quirks found (mirrored, none crash):
- `tare(n)` without monitoring resets that channel's tare to 0 (main.py:4903).
  The `else` belongs to `if self.qmc.flagon`, so the tare is cleared, not kept.
  With a formula on the channel, each further tare adds the new median to the old
  tare (main.py:4901), so repeating it grows the value.
- `pidRS(n)` has dead code: for devices 0 and 26 the nested
  `if self.ser.controlETpid[0] in {0,1,4}: pass` does nothing (main.py:10444-10447).
  `pidRS(0)` and below do nothing on other devices, since the `rs > 0` test fails.
- `pidDerivativeLimit(5.5)` fails: `int()` rejects a fraction, so nothing is set
  (main.py:10019). `pidILF` uses `float(eval(...))`, so `1/2` works in Python. The
  port reads plain literals only, as for the other commands.
- `popup(hello, world)` shows nothing: the timeout does not read, so Python's
  fallback raises and the log gets the error. The port reports "Could not read".
  The same happens for a quoted message with a non-numeric timeout.
- `toBool(eval(...))` makes any non-zero number true, so `alarm(1,2)` enables the
  alarm. `alarms(2)` and `autoCHARGE(2)` use the plain word list, so they are
  false. The port follows each command's own rule.
- `_` is replaced inside all text, so `message(hot_water)` shows "hot0water" when
  no result exists yet.
- `PIDtoggle` sets `lastArtisanResult` to the state it turns the PID into,
  before toggling. The port does the same.
- `PIDon` sets `lastArtisanResult` only while monitoring. The PID still switches
  on when not monitoring.

Tests: `command.rs` has four new parser tests (`pid_integral_limit_*`,
`pid_derivative_limit_*`, `tare_*`, `playback_drop_mode_*`) and `other_commands_*`
keeps only the commands still unsupported. `live.rs` has five new session tests
(`pid_limits_*`, `bad_pid_limit_*`, `playback_drop_mode_*`, `tare_*`), and the
unsupported-command test used `pidRS` (now `zoom(1)`, since `pidRS` is supported). `recorder.rs` has five tare tests
(median, mean of two, formula accumulation, extra channels, reset).

### Roast properties screen (artisan-ui-properties)
One quiet form driven only through `RoastEdits::apply`/`commit`, so
recalculation matches the Python dialog. Not included: ambient fields, cupping
label editing, batch-counter settings. The roast date is read-only.

### Energy and CO2 (artisan-roast-properties::energy)
`calcEnergyuse`, `measureFromprofile`, `calcCO2g` and `convertHeat` match the
real canvas.py on 60 generated cases, bit-exactly. Meter acquisition
(`getMeterReads`) is not ported. The energy values stored in profile1.alog
(written by Artisan 3.1.5) differ from today's source. The port follows the
current source.

### Cropster (artisan-importers::cropster)
`.xls` and `.xlsx` via calamine, compared with the unmodified cropster.py
(xlrd) on 986 synthetic variants across all supported languages. It has not
been tried on real Cropster exports (none in the repo).

### Ikawa and Santoker Cube (artisan-ble)
Byte-exact against the real ikawa.py and santoker.py. The Ikawa heartbeat
interval of 1 s is an assumption. Cube name matching is case-sensitive.
Python casefolds it.

### Comparator screen (artisan-ui-comparator)
Profile list, add-by-path, align buttons, curve toggles, overlaid chart, and
a phases table below the chart. Placing the phases below rather than in a
right column departs from DESIGN.md. Callers must enable the RoR limits:
without them the first samples reach about -293 °/min and flatten the band.
Screenshot: `docs/comparator.png`.

### Designer screen (artisan-ui-designer)
Drag, add and remove control points, landmark editor, spline degrees, C/F, and
"Create profile". Screenshot: `docs/designer.png`.
- `Designer::convert` reads `specialevents` as designer point indices, but a
  loaded profile's indices refer to its own `timex` (Python saves and
  restores event *times*, `eventtimecopy`). The view rebases events onto the
  nearest point by time. The model itself is unchanged.
- Changing C/F converts only the control points, not the base profile's other
  series.
- `remove_point` at index 0 mirrors Python's `timex[i-1]` wrap. The editor
  refuses to remove index 0.
- The deep BT dip from the sample's control points is real: the spline
  matches scipy to 1e-9, so Python's designer draws the same curve.

## WebLCDs (artisan-weblcds)

axum server with the same JSON message format as weblcds.py, so the original
page also works. The page is restyled per DESIGN.md. It was checked in
Chromium via Playwright with live pushes and no console errors
(`docs/weblcds.png`, `docs/weblcds-dark.png`). `examples/serve.rs` runs a demo.

- **Dark-mode time digits (fixed in review).** They defaulted to a fixed
  `#222222` and were invisible on the dark background. They now follow the
  theme (`var(--text)`).
- Every push is broadcast. Python drops sends within 30 ms of the previous
  one, which can lose the final value.
- Only the page is served: no jquery, bigtext.js or the alarm-clock font. The
  page reconnects with backoff.
- ΔET/ΔBT and extra LCDs are not sent, because weblcds.py's message format
  doesn't include them.

GUI integration (artisan-gui `web_lcd.rs`):

- Device panel, WebLCDs row: On/Off and the port (default 8080). The server
  starts at launch when it was on. A busy port is reported and leaves it off.
  Settings are `Gui/weblcds_on` and `Gui/weblcds_port` in the GUI settings file,
  not Python's `WebLCDs/active` keys.
- The server runs on its own one-thread Tokio runtime, so the frame loop only
  pushes values. Every sample that `poll_live` takes pushes BT and ET (one
  decimal, dashes when missing or outside -100..1000). The timer (`mm:ss` as
  Python's `stringfromseconds`) is sent once CHARGE is set, but only while
  recording (see the monitoring rule below).
- Payloads are built by `artisan_weblcds::update_web_lcds`, which mirrors
  `Canvas.updateWebLCDs` (canvas.py:4132). `tests/web_lcd_reference.rs` checks
  17 cases against the Python output in `tests/fixtures/update_web_lcds.json`,
  which `tests/gen_python_reference.py` makes by running the extracted function
  (`python3 -I tests/gen_python_reference.py <repo root> <out.json>`).
- Monitoring-only timer rule (ported): a push with BT or ET while
  `flagon and not flagstart` (monitoring, not recording; `Readout.recording`
  is false) sends no `time`. A timer-only push keeps it. Python's reason is that
  PID RS may set the timer while only monitoring (canvas.py:4136-4138).
- Alarm popups (ported, `WebLCDsAlerts`): the Alarm Popups setting is in the
  WebLCDs row of the Device panel, disabled while WebLCDs is off. It is
  `Gui/weblcds_alerts` (default off, as main.py:1583). When it is on, each
  popup action (alarm action 0, and ramp/soak rows with action 0) is sent as
  `{"data":{},"alert":{"text":...,"timeout":10}}`. The text is the whole alarm
  string, `#` parts included. The timeout is the alarm popup timeout, fixed at
  10 (canvas.py:2021; the GUI has no setting for it yet). No title is sent.
  Silent alarms (`alarms(false)`) raise no popup, as `processAlarm` does. The
  popups are queued by `LiveSession::take_popups` and sent by `poll_live` before
  the sample.
- Python quirks mirrored:
  - The alert is the last message the server stores, so a page that connects
    later gets the alert replayed until the next push (weblcds.py:105, 126-128).
    The Rust server does the same (`WebLcdServer::push`).
  - Python sends the whole alarm string to the popup (canvas.py:5941 splits
    `alarm_description` for the call-program action only, and canvas.py:5943
    emits `string`). So a `#comment` shows on the desktop and web popups. The
    Rust port keeps this.
  - A popup with a zero or missing timeout omits `timeout`. A negative one is sent
    as a negative number. `Alert.timeout` is `i64` for this.
  - An empty alert text is still sent (`alertText is not None`).
- Python bugs and gaps found in the same code (not copied):
  - The `popup(<m>[,<t>])` command (main.py:10068 and :10076) also goes through
    `showAlarmPopup`, so it also reaches the WebLCD clients when the setting is
    on. Ported: `Op::Popup` queues it with its timeout.
- Ported later: OFF sends dashes for BT and ET (`updateWebLCDs(bt=resLCD,
  et=resLCD)`, canvas.py:13213; one decimal, so `-.-`), and a new run's ON sends
  the timer `00:00` first, as `reset()` does (canvas.py:7713, run by OnMonitor
  at 12945).
- Not ported yet (same function, outside this change):
  - The desktop alarm popup is a modal `ArtisanMessageBox` (canvas.py:4177-4180).
    The GUI shows popup alarms only on the message line, as before.

## Screens in the desktop app

Properties, Compare and Designer open from the top bar in place of the chart,
with a Back button. Properties edits the loaded profile, or the live run's
metadata, which the saved .alog carries. Compare starts with the current
profile and has RoR limits on. Designer starts from the current profile, and
"Create profile" loads the result as the current, unsaved profile.
`ARTISAN_GUI_SCREEN=properties|compare|designer` opens a screen at start-up,
for screenshots. Clicks are covered by unit tests on the same handlers, not
by driving the mouse under Xvfb.

## Transposer (artisan-transposer)

Time and temperature mapping (discrete, linear and quadratic fits), target
validation, preview and apply. Checked against the real transposer.py dialog
methods (PyQt stubbed) on 16 scenarios per mode at 1e-9, with exact text
outputs. It includes a numpy.polyfit-compatible least-squares fit.

- As in Python, only BT (`temp2`) and the time axis are transposed:
  temperature targets are BT readings at events. ET, special events and
  timeindex stay unchanged.
- Python quirks kept: the DROP phase percentage is applied as
  `FCs + pct*DROP/100`; preview prefers phase targets while apply prefers time
  targets; `fit2str` strips trailing zeros from the whole string, so a
  constant of 10 prints as `1`.
- Changes: out-of-range event indices count as unset (Python raises), and a
  rank-deficient time fit leaves the samples unchanged.
- Not ported: copying targets from the background profile via table-header
  clicks (UI gestures).

GUI integration (artisan-ui-transposer, Transposer button in the top bar):

- Opens from the top bar next to Designer and Compare, or with
  `ARTISAN_GUI_SCREEN=transposer`. It needs a loaded file on screen: a live run
  has no editable time arrays, so the screen says to open a profile.
- Apply replaces the loaded profile in memory, as Properties does, and resets
  the roast identity to the local time now (Python's `apply()`). Save writes it.
  Apply with no effective target changes nothing. Back cancels, since nothing
  changes until Apply.
- The preview chart draws the loaded profile dashed and the result solid. Only
  events the profile has are drawn, as hairlines with labels.
- The screen follows DESIGN.md: sentence-case row labels, uppercase event
  labels on the chart. The screenshot is `docs/transposer.png`.
- Time text in the tables is unpadded (`9:30`), as the dialog's table shows it.
  The dialog's window-position memory and background-copy shortcuts are not
  ported.

## Background profile in the app

Load a .alog/.json/.csv as background, draw it in pale tints behind the
roast, align on CHARGE/DRY/FCs/DROP, nudge by ±1/±10 s and ±1/±5°, project
the live ET/BT ahead, replay its events, and show background values under the
readouts ("BG"). Screenshot: `docs/background.png`, with a shifted copy of
the sample as background.
- Projections use the recorder's plotted (smoothed, limited) RoR, because
  the unfiltered series is not exposed. Only the linear mode is offered.
- Playback is by time only, with ramps off. The 10 s detection window and the
  all-custom-types defaults have not been checked against Python's defaults.

## Math expressions (artisan-mathexpr)

A safe parser and evaluator (no eval) for Artisan's symbolic formulas,
including Artisan's series-name rewriting (Y/R/t/b/B/E/P/F/T, `[±k]`
shifts, `{expr}` braces and event keys). It matches the real
`eval_math_expression` on 1,470 evaluations (random and hand-written,
across background, AUC, realtime and offset contexts) to 1e-9, with identical
-1 results.
- Only names in Artisan's namespace exist: min, max, abs, trigonometry, exp,
  log, sqrt, radians, degrees, pow, bit, pi and e. `round`, `int` and the F/C
  helpers return -1, as in Artisan.
- Not supported: extra background curves B3+, complex literals, bitwise
  operators and keyword arguments.
- Pure evaluator: plotter-stack side effects and error logging are not
  emulated. Used by the recorder; not by alarms yet.
- **Shifted names before the first sample.** `canvas.py` binds `Y1[-1]`,
  `R2[+1]`, `t[-1]` and the like only when `len(sample_timex) > 0`, so a
  formula using them gives -1 on the very first sample. The evaluator
  fails the whole formula in that case too.

## PID panel (artisan-ui-pid)

`PidController` wraps artisan-pid with manual, ramp/soak and background-follow
SV sources, on/off and profile load/save. Its duty output equals a bare
artisan-pid PID over 600 steps. `PidPanel` is the egui panel. Screenshot:
`docs/pid.png`, from the simulated-plant demo, taken before the row cap
was lowered, so it shows "13 free".
- The ramp/soak table holds at most 8 rows, as Python's `svLen` ("should
  stay at 8 for compatibility reasons"). It was 16 in the first version,
  which Python would silently truncate.
- Not ported: positive/negative slider targets, invertControl, and the
  derivative/output filter and windup settings in the panel (they keep the
  artisan-pid defaults).
- Setpoint weights are read back from profiles. Python writes them but never
  reads them.
- Each ramp/soak row has an Action (the 27 entries of pid_dialogs.py, code =
  index - 1) and a Description. The slider entries use Artisan's default
  event names (Air, Drum, Damper, Burner) instead of the configured ones.
  The Beep column is kept in profiles but not shown: the app plays no sound.
- Wired into the desktop app (see "PID in live recording").

## PID in live recording (artisan-gui)

A "PID" screen edits the live session's controller. It ticks on every sample,
with PV from BT or ET, and in background mode uses
`artisan_background::follow::follow_setpoint`. SV and duty show in the
readout strip, and the SV is drawn as a dashed line.
- A ramp/soak row's action runs once its segment has passed, as
  `processAlarmSignal.emit(0, beep, action, description)` in pid_control.py;
  silent alarms skip it, and a popup goes to the message line.
- Output: the Hottop heater gets the duty (9600 8N1, as hottop.py; control
  must be taken first) and Fuji gets `set_sv`. Simulator and Delta report
  "PID output not supported". Stopping or switching the PID off sends heater 0.
  Not run against hardware.
- Alarm actions match canvas.py processAlarm: 17 RampSoak ON = ramp/soak mode
  + PID on, 18 RampSoak OFF = manual mode + PID off, 19/20 PID on/off,
  21 SV. The first version only changed the mode for 17/18. That was fixed
  in review, with a test. Python's "control buttons enabled" gate is not
  modelled.
- 22/23 Playback ON/OFF switch the app's playback toggle, as
  `turn_playback_event_ON/OFF` set `backgroundPlaybackEvents`.
- Background `::` events go to a Fuji PID only (the output that takes an SV),
  as `self.device == 0` in canvas.py. `SETSV::v` sends the setpoint.
  `SETRS::...` is parsed on the UI thread (`fuji_rampsoak::parse`; a text
  that cannot be split is noted), and the Fuji worker plans and sends it
  (`Write::RampSoak`, `FujiDevice::replay_setrs`). Row-level errors are
  reported by the worker, after the writes Python would have sent. Not run
  against hardware.

## Autosave (artisan-autosave)

Ported: the `.alog` filename (`generateFilename`, `parseAutosaveprefix`, including
the `'...'`/`"..."` sections, the `~field` table and the Qt date formats), the
automatic prefix and target paths (`automaticsave`), and the image dispatch in
`autosave()`. Checked against the real Python code by `tests/gen_reference.py`
(1400 filename and 350 automatic cases, Python 3.13) through `tests/reference.rs`.
Saves happen on OFF with CHARGE and DROP set, as `OffRecorder` does.

Python bugs, mirrored on purpose:

- **Shadowed energy fields.** Fields are replaced one name at a time, in list
  order. `~co2batch`, `~co2roast`, `~btubatch` and `~bturoast` come before
  their `...pergreenkg` twins, so `~btubatchpergreenkg` gives `1234.5pergreenkg`.
- **Field values are `re` templates.** `re.sub` expands backslashes in the value,
  so `\n` becomes a newline, `\\` a backslash, and bad escapes such as `\d`,
  `\1` or a trailing `\` make `re.sub` raise. The fields after that one stay
  unreplaced. The raise happens even when the field has no match.
- **Zero `green_density` discards all fields.** The `densityloss` division raises
  `ZeroDivisionError`, so `parseAutosaveprefix` returns the prefix with newlines
  removed and no fields replaced.
- **Newlines in a prefix without `~`.** Returned unchanged, so a newline stays in
  the file name.
- **Image after a failed save.** `automaticsave` writes the image even when the
  `.alog` could not be written (the path does not exist).

Deviations of the Rust port:

- Numbers are `f64`. Python int-valued fields differ. `float2str(0)` gives `''`
  for an int 0, which can happen for `whole_color` in a fresh session before any
  profile is loaded (loading converts it to float). Not modelled.
- Case-insensitive field names fold ASCII only. Python also folds `ſ` to `s` and
  Kelvin `K` to `k`.
- Paths are joined with POSIX rules, as `os.path.join` does on Linux and macOS.
- Qt date formats: only the tokens the autosave fields use, with English names.
- `currtime` and the GUI roast date: the clock is UTC, not local time.
- `lcd_decimal_places` is always true in the GUI (Python default).
- GUI (`artisan-gui/src/autosave.rs`): only the `.alog` is written. Not wired:
  image export, the recent-files list, the recorder clear, a prefix setting, and
  the profile values that Python computes but the Rust profile does not yet
  (weight and moisture loss, roast defects, ambient, energy, green and roasted
  density). Those fields render `0`.
- The Python PLUS and status messages are not modelled.

## Extra-device curves (artisan-gui `extras`)

- A loaded profile's extra-device channels are drawn as `canvas.redraw` draws them: one curve per
  channel whose `extraCurveVisibilityN[i]` is true (missing entries count as true), against the
  RoR axis when `extraDeltaN[i]` is set, in the stored `extradevicecolorN[i]`. Python loops over
  the shortest of `extratimex`, `extratemp1/2`, `extradevicecolor1/2` and `extraname1/2`; so does Rust.
- Labels go through `device_name_subst`: `name.format(etypes[0..3], mode)`, keeping the name on
  any format error (`t{FCS}`, a stray brace, an index past 4, mixed `{}`/`{0}` numbering). Format
  specs (`{0:>5}`) are not interpreted; such names are kept as they are.
- Differences: Python smooths the stored values before drawing; with its default "Smooth Spikes"
  the `-1` dropouts never show. Rust draws the stored values with `-1`/`None` as gaps, and every
  curve as a thin solid line (widths, styles, markers and fills are not used). Colours are
  `#rgb`/`#rrggbb`/`#rrggbbaa` or common matplotlib names. A colour that does not parse, or that
  would barely show on the canvas (black curves in dark mode), is drawn in the text colour.
  Extras do not widen the autoscaled temperature range.
- Live runs draw no extras yet: the app has no extra-device configuration (names, colours).
- Python does not recompute virtual devices on load. It recomputes them after a unit conversion
  or a device-settings change, and the app has neither yet, so `recompute_virtual_devices`
  is not called from the GUI.
- Screenshot: `docs/extra_devices.png` (profile1: DRUM, COOL, HT, Duty).

## Importing foreign roast logs in the app (artisan-gui `importing`)

- The open path bar has a format menu: Artisan, Cropster XLS, Giesen CSV, Loring CSV,
  Petroncini CSV, Rubasse CSV. Load runs the chosen `artisan-importers` importer with the
  arguments Python's `importExternal` passes (`etypesdefault`, `alt_etypesdefault`, the
  default flavor labels, `eventsExternal2InternalValue`) and shows the result like an opened
  profile. Errors name the file and the format.
- Python clears `curFile` after an import so saving does not overwrite the foreign file. The
  app always saves to the path typed in the field, so the same holds.
- ROEST CSV and Stronghold XLSX were added to the menu once their importers were ported.
- Not offered: RoastLog, RoastPATH and IKAWA URL (they download pages; the app makes no such
  requests).
- Default event type names are the English ones; Python passes the translated names.

## Curve similarity (artisan-profile `similarity`)

- `curve_similarity` ports `ApplicationWindow.curveSimilarity` (main.py:7146): the ET and BT
  RMSE between the roast and its background from the phases DRY point to DROP, the background
  shifted so both DROPs line up and interpolated like `numpy.interp` (with `-1` outside its
  range). `-1`, NaN and infinite values are ignored pairwise.
- The DRY start mirrors Python's reversed-array search: the lowest BT going back from the
  sample before DROP (the latest on ties), then the first `argmin` of
  `sign(bt - phases[1])` between them, plus one sample. A NaN sign wins `argmin`, as in numpy.
- Checked against the real function on 18 cases built from profile1 (time shift, offsets,
  waves, dropouts on either side, a cut background, other DROP indices, unset and
  out-of-range DROPs): `tests/similarity_reference.rs`, fixture from
  `tests/gen_similarity_reference.py`.
- Difference: with no pair left, Python's masked arithmetic returns numpy's `masked` constant,
  not `None`; Rust returns `None`.

## Alarm table editor (artisan-ui-alarms)

An egui panel for the Alarms dialog (`src/artisanlib/alarms.py`, `AlarmDlg`). `AlarmTable`
is the model without egui: the rows and the edit rules. `AlarmTableView::ui` draws it and
returns an `AlarmTableOutcome` (Apply, Loaded, Saved, Failed). The `.alrm` writer was already in
artisan-alarms (`AlarmSet::to_alrm_json`, checked against Python there), so that crate is
unchanged.

- Ported: the 12 columns with Python's combo-box lists and codes (From/Time through
  `alarmtime2menuidx`/`menuidx2alarmtime`, Source through `buildAlarmSourceList`, Condition
  `< > = ≠`, Action blank plus codes 0 to 25); Add (`addalarm` defaults), Insert (`insertalarm`),
  Delete (`deletealarm`, with or without a selection), Clear, All On, All Off, Copy Table
  (tab-separated); Load and Save of `.alrm` through a path field (the crate does the file IO);
  the ten alarm sets with Store and Activate; Load from profile, Load from background, Pop Up
  Timeout (0 to 120 s) and the label.
- Apply returns `AlarmDialogState`: the table as `savealarms` would store it, the sets, the file
  name and the options. The app copies these into `qmc.alarm*`.

### Python quirks (line numbers in `src/artisanlib/alarms.py`)

Mirrored unless marked otherwise.

1. All On and All Off (`alarmson`, 388-394) rebuild the table from the `qmc` lists without
   calling `savealarms` first. Edits not yet saved (descriptions, combo choices, If Alarm,
   Value) are lost. **Not mirrored**: the port keeps them.
2. Deleting a row moves a guard that names it to the row above, not to none (`deletealarm`,
   616 and 623: `guard_value >= selected_row` sets the text to `guard_value`). Test
   `delete_moves_references_and_points_one_at_the_row_above_the_deleted_one`.
3. Negative alarm times wrap (`alarmtime2menuidx[-2]`, 873). A stored `-2` shows "If Alarm" and
   is saved as `10`. The engine reads `-2` as START, so one Apply changes the alarm. Times that
   Python cannot index (below `-12` or above `10`) raise in `setalarmtablerow`, which stops
   `createalarmtable`; the port shows START for them.
4. A source past the end of the list is shown as ET (`setCurrentIndex(3)`, 888) and saved as ET.
   The loader sets BT for the same case (685-686). Both are kept.
5. Condition and action codes with no entry: the condition shows `<` and is saved as 0 (902);
   the action shows blank and is saved as -1 (940, and 801). Qt keeps the negative indices
   `-1` (condition) and `-2` (action), which save as they are.
6. A Value that does not parse is saved as 0.0 (`savealarms` 797-799), not the old value.
7. The Value is shown to one decimal (`float2float`, 904) and the validator allows one decimal
   (908). Python rounds a stored `1.25` to `1.2` the next time the dialog opens. The panel
   rounds what it commits (`set_value_text`), so it shows what Apply returns. The model's save
   path stores the typed value (`set_temperature_text`), which is what the replay checks.
8. An offset of 60 minutes or more is not shown: `time2QTime` (main.py 4692) makes an invalid
   QTime and the widget stays at 00:00, so the row saves as 0. Taken from Qt's QTime rules;
   not run.
9. The loader does not check list lengths (`importalarmsJSON`, 650-687). A file whose lists
   differ in length loads and fails later. **Not mirrored**: the port rejects such a file. The
   artisan-alarms loader already did this.
10. A file without `alarmnegguards` gets 0 for every row (664), so every "But Not" is alarm 1.
    Mirrored (the artisan-alarms loader defaults to 0).
11. Closing the dialog applies it: `closeEvent` (744-746) calls `closealarms`, which saves, and
    there is no Cancel. The port has only Apply. What closing the window means is left to the
    app.
12. A guard text naming no row (`-1 < guard_value < nalarms`, 773 and 782) is cleared on save
    without a message. The port clears it when the cell is edited.
13. Insert's default description ("Enter description", 497) is never used, because the row is a
    copy of the selected row, description included.

### Port decisions (not bugs)

- Python's Add with a row selected copies that row. The port has Add (defaults) and Duplicate
  (copy). Duplicate is new in the panel.
- Python hides the Alarm Sets tab and the Load and Pop Up row outside expert mode. The port shows
  both. The app can hide them.
- The Source list uses `deltaLabelUTF8` "Delta" (Linux). The caller can set other names, and the
  four Slider names of the Action column (`etypesf`, default Air, Drum, Damper, Burner).
- The headers are Python's (`createalarmtable`: Status, Value), not the names in the task
  brief ("Temp").

### Not ported

- `.alog` profiles: the app loads them with the profile (`loadAlarmsFromProfile`). Load only
  reads `.alrm`.
- File dialogs (paths are typed), the Help button, the Qt validators that block keys (the
  panel takes the text and clears what does not parse when it commits), the remembered column
  widths, and the grey background for fired alarms (`alarmstate` is runtime state, not part of
  `AlarmSet`).
- Copy Table's Option or Alt form (prettytable). Only the tab-separated form is written.

### Tests

- `table.rs` (31 unit tests): the add defaults, duplicate, insert and delete with guard moves,
  All On and Off, clear, guard, offset and value text, `comma2dot`, one-decimal rounding ties,
  the coercions for time, source, condition and action, and the combo labels.
- `tests/python_export.rs`: 8 hand-built tables. `tests/gen_export_reference.py` runs Python's
  `savealarms` and `exportalarmsJSON`, taken from `alarms.py` by `ast` with stub widgets and
  `comma2dot` from `util.py`. The Rust side sets the same cell states and must give the same
  `.alrm` bytes. It also reads Python's output back to the same rows.
- `view.rs` (12 tests): the panel draws both tabs in light and dark mode with a headless egui
  context, the row operations keep the selection, Store and Activate, save then load, error
  messages and Copy Table. The panel has not been looked at on screen.

### Alarm editor in the app (artisan-gui)

- An "Alarms" screen in the top bar hosts `AlarmTableView`. It opens on the alarms in use and
  the alarm file from the device panel. Apply makes the edited table the alarms in use (for a
  run in progress too) and remembers its file; Back leaves them unchanged. The editor's own
  Load and Save act on its table and file only, until Apply. Python's close also applied; the
  port asks for Apply.
- The alarm sets, the load-from-profile/background flags and the pop-up timeout are edited
  but not yet used by the app.
- Table cells now keep their column width, so headers and cells line up
  (`docs/alarm_editor.png`).

## Event buttons and sliders editor (artisan-ui-events)

What is ported: the Buttons and Sliders tabs of `EventsDlg` (`src/artisanlib/events.py`), as the
egui panel `EventsEditorView`, the model behind it (`EventsEditorState`, the button row
operations, the slider coercions and the combo mappings), and Load and Save of one palette of an
`.apal` file. The `artisan-events` model and `.apal` writer are reused unchanged.

- Buttons tab: Label, Description, Type, Value, Action, Documentation (the command template),
  Visibility, Color and Text Color. Add, Insert, Delete, and Buttons per row (2 to 50, the global
  `buttonlistmaxlen`). The table takes at most `buttons per row * 10` rows (`events.py:3268`).
- Sliders tab: Visibility (a checkbox named after the event type), Action, Command, Min, Max,
  Factor, Offset, Bernoulli, Step (1, 5, 10), Temp and Unit, in the Python grid order. The cells
  other than Visibility are disabled while the slider is off (`slider_visiblity_changed`,
  `events.py:1864`).
- Apply returns `EventsEditorState` with the sliders coerced as `saveSliderSettings` stores them
  (see the quirks below). Nothing reaches the application before Apply.
- New rows (`insertextraeventbutton`, `events.py:3282-3290`): type 4 (no event), value 0, action 0,
  empty command, visibility ON, colour `#808080`, text colour `white`, label `E`, description empty.

Python quirks and bugs found, which the port keeps unless noted:

1. Add copies the selected row (`events.py:3292-3305`). Add with a row selected appends a copy of
   that row's fields, not a default row. Insert does the same before the selected row.
2. Slider factor: the zero rule tests `== 0` for slider 1 (`events.py:3430`) but `== 1` for sliders
   2 to 4 (`events.py:3433`, `3436`, `3439`), which set them to 1.0 when they already are. A zero
   factor on sliders 2 to 4 is kept. Confirmed by running `saveSliderSettings` on stub widgets
   (`tests/gen_events_reference.py`, case "zero factors"). Replicated, so the port stores 0 there.
3. A blank Value stores -1.0, not 0.0 (`canvas.py:2808-2809`, `str2eventsvalue`), and the cell
   then shows `0`. Replicated.
4. Button action codes skip 7, `CallProgramWithArgument`: positions above 6 are stored +1
   (`events.py:3147`), and shown back with -1 above 7 (`events.py:2867`). A stored code 7 on a
   button therefore shows as "Hottop Heater" but presses as code 7. Not fixed: only a hand-edited
   palette can hold code 7.
5. A slider action index outside the combo box is silently stored as 0 on the next tab switch:
   `updateSliderTab` leaves the combo on "" (try/except, `events.py:2302-2318`) and
   `saveSliderSettings` stores index 0 (`events.py:3414-3417`). The port does the same in Apply.
6. The Visibility combo shows raw values other than 0 and 1 as OFF, because `setCurrentIndex`
   ignores positions past the list (`events.py:2883`). The raw value stays until the row is edited.
7. Slider Min and Max use a spin box with range 0 to 999 (`events.py:878`, `main.py:1880`). A
   stored value outside it is clamped on save, and Min above Max is stored swapped
   (`events.py:3423-3426` region, `int(min(...))` and `int(max(...))`). Replicated.
8. Step: stored 1 means steps of 10 and 2 means steps of 5 (`events.py:945`). The combo position
   swaps 1 and 2 (`slidercoarse2stepSizePos`, `events.py:1965-1971`), so it is its own inverse.
   Any stored step other than 1 or 2 is saved as 0.
9. The button table is saved only on OK, through `updatetypes` (`events.py:3752`), while the slider
   settings are saved on every tab switch (`tabSwitched`, `events.py:2132-2166`). Apply here is OK.
10. The label cell turns a typed `\n` (two characters) into a newline on save
    (`setlabeleventbutton`, `events.py:3071-3085`). Replicated, and shown back as `\n`.
11. Empty palette bytes: `makePalette(empty=True)` writes the offset column as integers
    (`main.py:27001-27015`, `[0, 0, 0, 0]`). The Rust writer writes floats (`0.0`). The two read
    back equal, but the file text differs for empty palettes. Tests check byte equality for a
    book of ten filled palettes and value equality for the others.
12. The app takes palette 0 of an `.apal` file and drops `maxlen` (`live::palette_from_apal`),
    while Python's `loadPalettes` loads all ten palettes and their buttons-per-row. The editor's
    Load takes the palette at the palette index you choose.
13. Buttons per row is a single global (`buttonlistmaxlen`, `main.py:3161`), not one per palette,
    although the `.apal` file stores `maxlen` per palette. The editor keeps the value of the
    palette it loaded and writes the same value into every `maxlen` entry it saves.

Left out (not ported):

- The Style, Annotations, Quantifiers and Palettes tabs. The quantifier fields of each slider are
  kept as loaded and written back unchanged. The Config tab is ported, see "Events Config tab" below.
- The slider calculator (`openSliderCalculator`, `events.py:3863-3930`).
- Transfer of buttons between palettes (`transferbuttonsto`, `events.py:2470`) and the backup and
  restore of all palettes (`events.py:2004-2016`). The editor works on one palette.
- Copy table to the clipboard (`copyEventButtonTabletoClipboard`, `events.py:2937`, prettytable).
- The colour-contrast warnings (`checkColors`) and the label substitution shown on the colour
  buttons (`substButtonLabel`, `main.py:26682`). The colour cell shows the hex code only.
- File dialogs. The editor takes a path as text, and the app decides where Load and Save look.
- The Python column widths, alternating row colours and tool tips.
- The panel has not been looked at on screen. The headless egui tests draw both tabs in light and
  dark mode, as the alarms panel does.

Files: `artisan-ui-events/` (new): `Cargo.toml`, `src/lib.rs`, `src/model.rs` (state, row
operations, coercions, colour parsing, `.apal` text), `src/labels.rs` (combo labels and mappings),
`src/file.rs` (one-palette `.apal` Load and Save), `src/view.rs` (the panel and its tests),
`tests/python_events.rs` and `tests/gen_events_reference.py` with `tests/fixtures/python_events.json`.
Regenerate the fixture with `python3 -I tests/gen_events_reference.py <repo root> tests/fixtures/python_events.json`.

## Extra devices settings (artisan-ui-devices)

Ports the "Extra Devices" tab of the Devices dialog (`src/artisanlib/devices.py`,
`DeviceAssignmentDlg`) and the `ExtraDev` settings group. Crates: `artisan-settings`
(`src/extra_devices.rs`, model and `.aset` I/O), `artisan-ui-devices` (`profile.rs`, `recorder.rs`,
`labels.rs`, `colour.rs`, `view.rs`).

### Public API

- `artisan_settings::ExtraDevices`: `devices: Vec<ExtraDevice>` plus the column widths. Not a tuple
  newtype: the flags past the last device (`nLCDS` = 10 lists) must be kept, see the first quirk below.
  - `from_settings(&Settings)`, `write_settings(&mut Settings)`: the `ExtraDev/` keys.
  - `from_lists(&ExtraDeviceLists)`, `to_lists()`: the list form that the settings and profiles share.
  - `add()`, `delete(x)`, `delete_target(selected)`, `reset()`, `copy_text()`.
- `artisan_settings::{device_choices, DeviceChoice, device_display_name, registry_name}`: the combo.
- `artisan_ui_devices::profile::{from_profile(&Profile), write_profile(&ExtraDevices, &mut Profile)}`,
  plus `encode_name` and `decode_name` (`encodeLocalStrict` and `decodeLocalStrict`).
- `artisan_ui_devices::recorder::{extra_math(&ExtraDevices), apply_to(&ExtraDevices, &mut RecorderSettings)}`.
- `artisan_ui_devices::ExtraDevicesView::new(ExtraDevices, LabelContext)`, then
  `ui(&mut self, &mut egui::Ui, dark: bool) -> Option<ExtraDevicesOutcome>`, where
  `ExtraDevicesOutcome::Apply(ExtraDevices)`.
- `artisan_ui_devices::LabelContext { etypes: [String; 4], mode: String }`: the `{0}`..`{4}` placeholders.

### Storage

- Group `ExtraDev` in the `.aset` (`main.py` `setExtraDeviceSettings`). Keys: `extradevices`,
  `extraname1/2`, `extramathexpression1/2`, `extradevicecolor1/2`, `extraLCDvisibility1/2`,
  `extraCurveVisibility1/2`, `extraDelta1/2`, `extraFill1/2`, `devicetablecolumnwidths`.
- Lists of two or more elements are plain comma text; one element is `@Variant`; empty is `@Invalid()`.
  The shared `artisan-settings` value layer already does this.
- Profile (`.alog`) keys have the same names. They are written with `unicode_escape` text for labels,
  formulas and colours.
- The shipped `.aset` files that have an `ExtraDev` group (138 of the 265) are checked in `artisan-settings/tests/extra_devices.rs`. Keys present in a file come back
  unchanged, with one padding case (see below). Keys absent from a file come back as their defaults.

### Python quirks (as ported or left as they are)

1. The flag lists are always `nLCDS` (10) long, but there is one device row per entry in the other
   lists. A flag past the device count is live: `delextradevice` (`devices.py:3290-3305`) pops at `x`
   and pads at the end, so a spare flag moves into a row after a delete. `profile1.alog` has
   `extraLCDvisibility1[9] = True` with six devices. The model keeps those spare slots for this reason.
2. Default flags differ by path. `addDevice` (`main.py:14425`) sets the new LCD flags to True.
   `delextradevice` (`devices.py:3291`), `ensureCorrectExtraDeviceListLength` and `resetExtraDevices`
   pad with LCD False. The model uses `Slot::ADDED` and `Slot::PADDING` accordingly.
3. `addDevice` always appends device 25 (`+Virtual`) (`main.py:14406-14408`). The Add button is
   disabled at `nLCDS` devices (`enableDisableAddDeleteButtons`), but `addDevice` itself does not check.
4. Load clamps device ids: out of range, or `NONE` (18), becomes 25 (`main.py:15341`). A profile
   does not clamp (`setProfile`), so the profile path keeps the raw id. The panel shows `Virtual` for
   a `NONE` or out-of-range id, and Apply stores 25, as `savedevicetable` writes back from the combo.
5. A hidden registry device (`-` prefix, for example id 19 `-ARDUINOTC4`) is not in the combo. The
   row is built with `setCurrentIndex(devices.index(dev_name))` (`devices.py:2889`), which raises. The
   row-loop handler logs it and skips the row (`devices.py:2999-3000`). The next `savedevicetable` then
   reads a missing cell and aborts. The Rust panel lists the stored name instead, so the row shows what is saved.
6. The combo offers 201 entries: every registry device except `-` and `NONE`, with `+` dropped and
   sorted by name (`devices.py:2865-2870`). No name appears both plain and with `+`, so the id lookup
   is unambiguous.
7. `setProfile` truncates label and formula lists to `nLCDS` (`main.py:15651-15657`). Labels for
   devices 11 and above are then padded with `Extra 1` and `Extra 2`. The Rust `profile::from_profile`
   keeps every label. This is a deliberate difference, not ported.
8. Profile labels, formulas and colours are `unicode_escape` text (`main.py:16990`, `decodeLocalStrict`
   at `main.py:15651`). `encode_name` and `decode_name` mirror that. A malformed escape gives the
   default, as Python's exception does.
9. "Copy Table" (`devices.py:3029-3110`) writes `color1Button.palette().button().color()`, which is the
   Qt button palette colour, not the stored `extradevicecolor1`. The stored colour is what the Rust
   copy writes, so the two differ. Python's alt-click copy uses prettytable; this port does not.
10. Python applies every edit at once (`savedevicetable`, `updateLCDvisibility*`). The panel keeps its
    edits until Apply, as the Alarms panel does.
11. Python does not check formulas or colours in this tab (`devices.py:3355-3358`). A formula that does
    not parse is marked "Does not parse" in the panel, using `artisan_mathexpr::Expr::parse`. The
    recorder evaluates such a formula to -1.
12. `resetExtraDevices` keeps `devicetablecolumnwidths` (`main.py:14804-14839`). The model does the same.

### Left out

- The Phidget, Yocto, Modbus and S7 per-device tabs (out of scope).
- "Help" for the extra-device table (opens Python's help page).
- Python's per-row colour dialog and the contrast check (`checkColors`, `devices.py:3507`). The colour is typed text.
- The Python colour dialog's alpha handling. Colours are stored as typed, with `#rrggbbaa` accepted.
- Writing the `NONE` device. An extra device cannot be `NONE`, as in Python.

## Events and extra devices in the app (artisan-gui)

The two editors above are tool screens of the app: **Buttons** (`ARTISAN_GUI_SCREEN=buttons` or `events`; named so it is not confused with the Events column toggle,
![](docs/events_editor.png), ![](docs/events_sliders.png)) and **Extras**
(`ARTISAN_GUI_SCREEN=extras`, ![](docs/extra_devices_editor.png)).

- Events opens on the palette in use (the one loaded from the preferences' palette file), with
  that file in its path field. Apply makes the edited buttons and sliders the palette in use, for
  a run in progress too (its sliders return to their minimum), and stores the path field as the
  palette file. Load and Save only change the editor and its file. Back leaves the palette alone.
  Buttons per row is kept for the session only; the palette strip does not wrap by it yet.
- Extras opens on the extra devices in the preferences, which are read and written under
  Artisan's own `ExtraDev/` keys, so an Artisan `.aset` file's devices show up. Apply stores them
  in the preferences; the next ON records them. A run in progress keeps the devices it started
  with (Python changes them at once).
- A run sets the recorder's `extra_math` from the devices, draws their curves with the device
  labels, colours, curve visibility and delta-axis flags (as a loaded profile's are drawn), and
  saves the device keys (`extradevices`, `extraname1`, ... `extraFill2`) with the recorded
  `extratimex`/`extratemp1`/`extratemp2`.
- Recorder change: a fresh series has as many extra devices as are configured, or as the device
  delivers when that is more. Before, it only had the device's channels, so a `+Virtual` device
  (which reads nothing and is computed from its formulas) was never computed. Python samples one
  entry per configured extra device, with `-1` from a virtual one before its formula runs.
- Only virtual devices produce values: the other device types in the combo have no driver for
  their extra channels in the app yet, so their curves stay empty (`-1`).

## Palette rows and the statistics mode (artisan-gui)

- **Button rows** (`button_rows`): the palette strip lays out the event buttons as Python's
  `realignbuttons` (main.py ~26742) does. Buttons before the first visible one are not placed;
  from there buttons fill rows of `buttonlistmaxlen` in order, a hidden button keeping its place;
  at most `NUMBER_OF_EXTRABUTTON_ROWS` (10) rows, and buttons past them are not placed. Each row is
  centred. Buttons per row is persisted under `ExtraEventButtons/buttonlistmaxlen` (default 14),
  set by the Buttons screen's Apply, and taken from the palette file's `maxlen` when the palette
  is loaded (Python's `setPalette` does the same, main.py ~26945). Python rounds the corners of
  button groups; the strip draws square buttons.
- **Statistics mode**: `RoC/statisticsmode` (default 1). A click on the statistics line moves to
  the next of the four modes, as Python's right click outside the axes while not sampling does
  (`(statisticsmode + 1) % 4`, canvas.py:3876): 0 (`MET`, `RoR`, `AUC`, `CM`, `FC`), shown here
  with a background, so `CM=` is there: ![](docs/statistics_mode0.png); 1 (roast properties);
  2 (total energy and CO2) and 3 (roast energy and CO2), from
  `artisan_roast_properties::energy_statistics_line`: ![](docs/statistics_mode2.png). For modes 2
  and 3 the energy settings come from the opened profile over the defaults, as setProfile loads
  them (main.py:13787), and the unit is `EnergyUse/energyresultunit_setup` (default 0, BTU).
  The label language is English and the graph font 0, so CO2 has its subscript; Python's
  Windows-before-10 case (no subscript) does not arise.
  CM compares with the background profile as loaded: `curveSimilarity` lines both DROPs up itself,
  so the alignment and nudges do not change it.

## PID ramp/soak sets (artisan-ui-pid)

Python keeps three stored ramp/soak sets next to the active table (`RSLen`, pid_control.py:1191).
Each set has a label and eight rows (`RS_svLabels`, `RS_svValues`, ..., pid_control.py:1192-1198).
The Rust port keeps them in `PidSettings::rs_sets` (`[RsSet; RS_SETS]`, `RS_SETS` = 3), and
`pidRS(...)` loads one into the active table (`label` and `rows`). Code: `src/rs_sets.rs`.

- **Load** (`PidSettings::load_rs_set`, `PidController::load_rs_set`): copies the set's label and
  rows into the active table, as `setRSpattern` does (pid_control.py:1824-1837). Only those two
  change. The manual SV, gains and triggered alarms do not.
- **Store** (`store_rs_set`): copies the active label and rows into a set. Python has no single
  action for this. Its RS tabs store on OK (`saveRSs`, pid_dialogs.py:1552-1571, called from
  1717), and the Rust panel's Store button is the equivalent.
- **Find** (`find_rs_set`): exact, case-sensitive, first match (`findRSset`,
  pid_control.py:1842-1849, `list.index`).
- **Number** (`pid_rs_command`, `read_arg`): a set number is `int(eval(arg))`. Set `n` loads
  when `1 <= n <= 3` (index `n-1`, main.py:10449, `setRSpattern(rs-1)`). A number of 0 or below does
  nothing.
- **Label**: a quoted label (`pidRS('Roast')`) loads the first set with that label. An unknown
  label does nothing.
- **JSON**: `rs_sets_to_json` / `apply_rs_sets_json`, under `"rs_sets"` in the PID preferences.
  Each set is `{"label", "rows": [{"sv","ramp","soak","action","beep","description"}]}`, the row
  shape of artisan-gui's settings JSON. A missing key, or a missing field, keeps the current value,
  so older preferences load unchanged.
- **Defaults**: each set has an empty label and eight default rows, as the Python lists start out.

### `pidRS(...)` argument rules (main.py:10442-10460)

Python runs `int(eval(arg))` on the argument. The port reads the same literal forms without
`eval`:

| argument | Python | Rust |
|---|---|---|
| `2`, `+2`, `2.0` | int 2 (set 2) | loads set 2 |
| `1e0` | float 1.0, `int()` gives 1 (set 1) | loads set 1 |
| `2.9`, `' 2 '`, `'2'` | `int()` truncates; a quoted number is a number | loads set 2 |
| `True` / `False` | 1 / 0 | loads set 1 / nothing |
| `4`, `1_0`, `99...9` | out of range: echoed, nothing loaded | `OutOfRange` (echoed) |
| `0`, `-1`, `0.5` | `rs>0` fails: nothing, no echo | `Ignored` |
| `010` | a syntax error in Python 3, so the label path, then a logged NameError/SyntaxError | `Ignored` |
| `'Roast'`, `"Roast"` | label path, `str(eval())` | loads the first set labelled `Roast` |
| `Roast` (bare) | NameError, logged, nothing | `Ignored` |
| `''` | label `''` (the first empty set, when there is one) | same |
| `1+1` | `2`, so set 2 | `Ignored` (expressions are not evaluated) |

Outcome: `PidRsOutcome::{Loaded(n), OutOfRange, Ignored}`. `echoes()` is true for `Loaded` and
`OutOfRange`. The app sends the `Artisan Command: pidRS(...)` echo only then.

### Python quirks, kept or not

- **Device 0 and 26 ignore numbers** (main.py:10443-10448). The branch is `if self.ser.controlETpid[0]
  in {0,1,4}: pass`, so a number does nothing and does not fall through to the label path. A
  label still works there, because only an exception reaches the label path. The Rust call takes
  `numbers_apply: bool`, which the app sets to `false` on devices 0 and 26.
- **Echo differs by path.** A number is echoed even when out of range (the echo follows
  `setRSpattern`, which ignores `n >= RSLen`, pid_control.py:1827). A label is echoed only when found
  (main.py:10458). Kept: `OutOfRange` is echoed.
- **`eval_limit` = 300** (main.py:8563) cuts the argument before `eval`, so a long label whose
  closing quote is past the cut is a syntax error. Kept: the port takes 300 characters first.
- **`eval` runs any expression.** `pidRS(1+1)` loads set 2 and `pidRS(2*1)` too. Not kept: the
  port reads literals only, as `command.rs` does for `pidSV` and the other numbers.
- **Unknown label is logged.** `findRSset` raises `ValueError` from `list.index` and logs it with
  `_log.exception` (pid_control.py:1845-1847), so a typo in a profile or button logs a traceback.
  The port does nothing and logs nothing.
- **Empty labels.** Every set starts with `''`, so `pidRS('')` loads set 1. Kept.
- **Negative index.** `setRSpattern` tests only `n < RSLen` (pid_control.py:1827), so a negative
  `n` would index from the end. Not reachable from `pidRS`, because `rs>0` and `findRSset` never
  give a negative. `load_rs_set` rejects it.
- **Aliasing: a loaded set and the active table are one list.** `setRSpattern` assigns
  `self.svValues = self.RS_svValues[n]` (pid_control.py:1829-1835), so later in-place edits to the
  table also change the stored set. The defaults share one list too (`[[0.0]*svLen]*RSLen`,
  pid_control.py:1193-1198) until `saveRSs` or a settings load replaces them. The port copies
  values, so no aliasing. Not kept, deliberately.
- **Double unit conversion of a loaded set.** Because of that aliasing, `conv2fahrenheit` converts
  the active table (pid_control.py:1407-1409) and then the stored set (1410-1413) again, and the
  same list is converted twice. Checked by running `setRSpattern(1)` then `conv2fahrenheit()`
  with the real code: value 100 becomes 413.6 (212 then 413.6), while set 1, not loaded, becomes
  212. `conv2celsius` has the same pattern (1368-1374). Not kept: the port has no unit conversion
  of the sets (the panel is in one unit at a time), so this does not arise.
- **`RS_total_time` is not recomputed on load.** It is set only in `pidModeInit`
  (pid_control.py:1432) and the countdown reads it (1646). Loading a set while the PID runs
  changes the segment times (read per step, pid_control.py:1651-1674) but not the countdown total.
  The port has no such total: a table change resyncs the runner (`PidController::set_settings`,
  which keeps the segments already passed). Whether the Python countdown and the port's runner
  agree after a mid-run load was not checked.
- **Triggered alarms are not reset on load.** `svTriggeredAlarms` is reset only in `pidModeInit`
  (pid_control.py:1433). Loading a set in the port does not touch alarm state either.
- **Two load paths disagree.** The dialog's RS button (`setRS`, pid_dialogs.py:1378-1393) loads
  the widgets of the RS tab, which may hold unsaved edits. `pidRS` loads the stored arrays, which
  change only on OK. The port has no dialog, so only the stored-set path exists.
- **Settings keys.** Python saves `RS_svLabel<n>`, `RS_svValues<n>`, ... with all eight entries
  (main.py:18716-18730 load, 20610-20617 save). The Rust prefs use the `"rs_sets"` JSON key. Python's
  QSettings keys are not imported.
- **`RSLen` is `Final`.** The count is fixed at 3 in both. Python has eight rows per set (`svLen`);
  the port stores the rows as the table has them (at most 8) and defaults a set to 8 empty rows.

### Wiring (artisan-gui, not edited here)

1. `pid.rs` `settings_to_json`: add `"rs_sets": artisan_ui_pid::rs_sets_to_json(s)`.
2. `pid.rs` `settings_from_json`: after the other fields,
   `artisan_ui_pid::apply_rs_sets_json(&mut s, v.get("rs_sets").unwrap_or(&Value::Null));`
   (a `Null` is a no-op).
3. `command.rs`: add `Op::PidRs(String)` (the text between the parentheses). Parse with
   `if let Some(arg) = call(cs, "pidRS") { return Op::PidRs(arg.to_owned()); }` before the
   `Op::Unsupported` fallback. Update the test that lists `pidRS(2)` as unsupported.
4. `run_artisan_command`: `let out = pid.pid_rs_command(&arg, !matches!(device, 0 | 26));` (device is
   the recorder's device id, Python `qmc.device`), then if `out.echoes()` send the message
   `format!("Artisan Command: pidRS({arg})")`.

The line in the "PID" section above that says `pidRS(n)` "cannot select" a set is now out of date
once step 3 and 4 are done.

## Alarm sets (artisan-alarms `sets`)

Ports the ten stored alarm sets: `alarmsets` and `alarmsetlabel` (canvas.py:263-264, 1547,
1578-1580), the Store and Activate transfers (alarms.py:281-326), the `alarmset(...)` script
command (main.py:10508-10520) and the `Alarms/alarmsets` and `Alarms/alarmsetlabel` settings
(main.py:18578-18632, 20856-20873).

Checked against Python. `crates/artisan-alarms/tests/gen_alarmsets_reference.py` takes
`lists2AlarmSet`, `alarmSet2Lists`, `getAlarmSet`, `setAlarmSet`, `selectAlarmSet` and
`findAlarmSet` from canvas.py, and `setAlarmSetLabels`, `setAlarmSet` and `setAlarmTable` from
alarms.py, by ast, and runs them on stubs. It makes 100 random cases (1,400 operations, seed
20260302). `tests/sets_reference.rs` replays them and compares the ten sets, the label, the table
and each result after every step. A second check: `write_settings` on empty sets gives the same
`alarmsetlabel` and `alarmsets` lines as the shipped `HOME.aset`, byte for byte. That file reads
back as ten empty sets.

Model. A stored set is `StoredAlarmSet`, with Python's twelve items as parallel lists
(`makeAlarmSet`). The table is still an `AlarmSet` of rows. `StoredAlarmSet::from_alarm_set`
is the mapping that savealarms writes (alarms.py:748-800). `to_alarm_set` is the Activate
direction. Settings are read and written by `AlarmSets::from_settings` and `write_settings`,
using the Qt encoding: nested lists are `QVariantList`s, ints are `Int` (`LongLong` past 32 bits),
and floats are `Double`.

Behaviour that is ported:
- Store copies the table into the chosen set, with the label field's text as the label, and
  clears the alarms file name (alarms.py:297-300). Without a choice, or with an index out of
  range, nothing happens (alarms.py:295-296, 321-322).
- Activate makes the set's label the current label and the set's lists the table (canvas.py:
  5859-5878, alarms.py:320-325). The alarms file name is kept.
- The choice is cleared after Store and after Activate (`setAlarmSetLabels` sets the index to -1,
  alarms.py:289, 325).
- `getAlarmSet` and `selectAlarmSet` act only for 0 <= n < len (canvas.py:5843-5844, 5861).
- `findAlarmSet` returns the first exact label match (canvas.py:5890-5900).
- `alarmset(n)` clamps n to 0 through 9 (main.py:10511), `command_index`.
- The settings `alarmsets` is read only when it is exactly ten lists of twelve items
  (main.py:18628-18631). Otherwise the sets stay as they are. `from_settings` returns `None`, and
  the caller keeps its own sets.

Python quirks, mirrored on purpose:
1. Two label fields. The Alarm Table tab has `alarmLabelEdit` (alarms.py:154), and the Alarm Sets
   tab has `transferalarmesetcurrentset` (alarms.py:204). Tab switches copy one into the other
   (`tabSwitched`, alarms.py:328-342), and closealarms reads the table tab's field (alarms.py:733).
   The port keeps one label, `AlarmDialogState::set.label`, shown on both tabs.
2. `setAlarmSetLabels` lists all ten sets, and an empty set shows as `"N "` with a trailing space
   (alarms.py:281-289). `AlarmTableView` uses the same text (`set_text`).
3. Store clears `alarmsfile` (alarms.py:299-300). Activate does not, and selectAlarmSet does not
   touch it (canvas.py:5859-5878).
4. `findAlarmSet('')` matches the first empty set, so `alarmset('')` selects the first empty
   slot (canvas.py:5890-5900, main.py:10517-10518). Labels compare exactly, and case matters.
5. Activate resets the trigger state: `self.alarmstate = [-1]*len(self.alarmflag)`
   (canvas.py:5878). `AlarmSets::activate` does not touch `AlarmEngine`. The caller must reset the
   engine's fired state when it applies an activated set.
6. The script clamp is the literal 9 (main.py:10511), not ALARMSET_COUNT - 1. The value is the same.
7. `canvas.setAlarmSet` (canvas.py:5850-5856) has no range check, so a negative n writes from the
   end of the list. The dialog guards its calls (alarms.py:296), so this cannot happen from the UI.
   `AlarmSets::store` checks the range.
8. `lists2AlarmSet` gives an empty set for any item count other than 12 (canvas.py:5919-5923), with
   no error. Only the settings loader checks the count, and it then keeps the old sets
   (main.py:18630-18631).
9. The label is read inside `if settings.contains('alarmtime')` (main.py:18578-18581). Line 18632
   reads it again with the current value as default, so a missing key gives the empty label.
10. Empty lists are written as empty `QVariantList`s, not `@Invalid()`. This matches the shipped
    file (see the byte test above).
11. `clearalarms` sets the label to '' (alarms.py:377), but the Sets tab field keeps its text until
    the next tab switch. The port has one label, so there is no stale text.
12. The profile carries only `alarmsetlabel` (main.py:13657 load, 17022 save). The sets are
    settings only. Loading an alarm file sets the label from the file, or '' when it has none
    (main.py:27164-27166).
13. Type coercion. Python keeps whatever is in the lists. The reader coerces with the Python
    `int`, `float` and `str` rules (`py_int`, `py_float`, `py_str`). A list of floats given as flags
    would read back as ints. The writer always writes the typed forms above.
14. Lists of different lengths. Python fails later, in `createalarmtable`. `to_alarm_set` gives
    one row per flag, and any other field that is short takes its `Alarm::default()` value.

Left out:
- The `alarmset(<expr>)` label form. Python evaluates the argument with `eval` (main.py:10517).
  The command parser belongs to artisan-gui, which should use `AlarmSets::find_label` for the
  lookup and `command_index` for the number.
- The signal wiring (`alarmsetSignal`, canvas.py:238 and 2228) and the Load and Save buttons of the
  settings page. These are the coordinator's job.
- The profile's `alarmsetlabel` read and write (main.py:13657, 17022), which the profile code
  owns.
- Qt's own round trip of settings written by other Artisan versions. Only the shipped
  `HOME.aset` was checked.

## Tares and pidRS in the app (artisan-gui)

- **Tares** are kept in the preferences under Artisan's `ChannelTares` key (22 values: ET, BT,
  then two per extra device), as Python keeps `channel_tare_values` on the main window and saves
  it (main.py:19131, 20901). A new run starts with them (`Recorder::restore_channel_tare`, which
  pads missing channels with 0 and ignores extra values), and a `tare(n)` command's change is
  copied back after each poll. Before, every run started at 0.
- **`pidRS(...)`** is the `Op::PidRs` command. It calls `PidController::pid_rs_command` with
  the session's device id (`set_device_id`, the preferences' `Device/id`, which is Python's
  `qmc.device` and is kept for the simulator too): numbers do nothing on devices 0 and 26,
  labels still load. When Python echoes (a set loaded, or a number out of range) the message
  line shows `Artisan Command: pidRS(...)`. The stored sets are saved with the other PID settings
  as `rs_sets` in the `Gui/pid` JSON; older JSON without it keeps the defaults.

## Alarm sets in the app (artisan-gui)

- The ten stored sets and the current label are preferences under Artisan's own keys
  (`Alarms/alarmsets`, `Alarms/alarmsetlabel`). A stored value of the wrong shape gives empty
  sets here; Python keeps the sets it already has, which at start are the empty ones too.
- The Alarms screen opens with the sets and the label (![](docs/alarm_sets.png)); Apply stores both, makes the table the
  alarms in use, and gives a run in progress the table and the sets.
- `alarmset(n)` / `alarmset('label')` (`Op::AlarmSet`): an integer (Python `int()` of the text) is
  clamped to 0..9; otherwise a quoted label activates the first set with it. Python `eval`s the
  label text, so expressions work there; here only a plain quoted string is a label and anything
  else does nothing (a bare word is a NameError in Python and does nothing there too). Activation
  starts a new alarm engine, so every alarm is armed again (`alarmstate = [-1]*n`,
  canvas.py:5878), and the message line shows the `Artisan Command:` echo. The app takes the
  activated table as the alarms in use, with its label, after the poll.
- A saved live profile carries the alarm table in use with its `alarmsetlabel`, an empty table
  when there is none, as saveProfile writes them (main.py:17022). Opening a profile does not load
  its alarms: Python does that only with "Load alarms from profile" on, which is not ported.

## Events Config tab (artisan-ui-events)

What is ported: the Config tab of `EventsDlg` (`src/artisanlib/events.py`, `tab1layout`,
`events.py:1559`). That is the four event type names and their Show boxes (type 5 is the fixed
`--`), the Markers style, Snap, Descr. with its length, Event Button, Annotations, Show on BT,
Time Guide, the CHARGE timer and its seconds, CHARGE and DROP with their modes, TP and MET.

Crates: `artisan-ui-events/src/config.rs` (the model, no egui: `EventsConfig`, with the settings
read and write), `src/view.rs` (the third tab, "Config", of `EventsEditorView`), and
`tests/gen_config_reference.py` with `tests/fixtures/python_config.json` and `tests/python_config.rs`.
Regenerate the fixture with `python3 -I tests/gen_config_reference.py <repo root> tests/fixtures/python_config.json`.

### Public API

- `config::EventsConfig`: `etype_names: [String; 4]`, `default_etypes_set: [bool; 5]`,
  `show_etypes: [bool; 5]`, `show_events`, `graph_style: i64`, `clamp_events`, `render_events_descr`,
  `events_label_chars: i64`, `annotations_flag`, `show_events_on_bt`, `event_button`, `charge_timer`,
  `charge_timer_period: i64`, `auto_charge`, `auto_drop`, `auto_charge_mode: i64`,
  `auto_drop_mode: i64`, `mark_tp`, `show_met`, `show_time_guide`. `Default` is Python's defaults.
- `EventsConfig::from_settings(&Settings)`, `write_settings(&self, &mut Settings)` (every key, as
  `saveAllSettings` writes with no defaults to compare), `normalised(self)`, and
  `set_bar_style_index(&mut self, position) -> bool` (the Markers combo).
- Free functions: `etype_default(i, &set)`, `default_etype_names(&set)`, `etype_names_are_storable`,
  `bar_style_index(show, style)`, `clamp_enabled(style)`. Constants: `DEFAULT_ETYPE_NAMES_ALL`,
  `ALT_ETYPE_NAMES_ALL`, `EVENT_LABEL_CHARS_MIN/MAX`, `CHARGE_TIMER_MAX`, `BAR_STYLE_LABELS`,
  `AUTO_MODE_LABELS`.
- `EventsEditorView::with_config(EventsConfig)`, `config() -> &EventsConfig` (the applied config),
  `config_draft() -> &EventsConfig` (the edits). `set_event_type_names` sets both copies.
- `EventsEditorView::new` and `EventsEditorOutcome` are unchanged. Apply still returns
  `EventsEditorOutcome::Apply(EventsEditorState)`, and the config is read with `view.config()` after
  it. The config is not in the outcome, because `EventsEditorState` and `EventsEditorOutcome` are
  matched by `artisan-gui` (`app.rs:638`, `app.rs:1040-1044`), and a new field or variant would
  break that build.

### Settings

Group `events` unless the key says otherwise. Each key is read in `settingsLoad` (`main.py`) and
written in `saveAllSettings`. The group and the key of each are checked against the Python source
in the fixture (`keys`).

| Key | Field | Python attribute | Default | Load | Save |
| --- | --- | --- | --- | --- | --- |
| `events/etypes` | `etype_names` | `qmc.etypes` | Air, Drum, Damper, Burner | `main.py:18226-18237` | `main.py:20318-20328` |
| `events/default_etypes_set` | `default_etypes_set` | `qmc.default_etypes_set` | 0 0 0 0 0 | `main.py:18221-18225` | `main.py:20313` |
| `events/showEtypes` | `show_etypes` | `qmc.showEtypes` | all True | `main.py:18244` | `main.py:20335` |
| `events/eventsshowflag` | `show_events` | `qmc.eventsshowflag` | 1 | `main.py:18238` | `main.py:20329` |
| `events/eventsGraphflag` | `graph_style` | `qmc.eventsGraphflag` | 2 | `main.py:18221` | `main.py:20314` |
| `events/clampEvents` | `clamp_events` | `qmc.clampEvents` | False | `main.py:18239` | `main.py:20330` |
| `events/renderEventsDescr` | `render_events_descr` | `qmc.renderEventsDescr` | False | `main.py:18240` | `main.py:20331` |
| `events/eventslabelschars` | `events_label_chars` | `qmc.eventslabelschars` | 6 | `main.py:18241` | `main.py:20332` |
| `events/annotationsflag` | `annotations_flag` | `qmc.annotationsflag` | 1 | `main.py:18242` | `main.py:20333` |
| `events/showeventsonbt` | `show_events_on_bt` | `qmc.showeventsonbt` | False | `main.py:18243` | `main.py:20334` |
| `events/eventsbuttonflag` | `event_button` | `aw.eventsbuttonflag` | 0 | `main.py:18219` | `main.py:20312` |
| `events/chargeTimer` | `charge_timer` | `qmc.chargeTimerFlag` | False | `main.py:18248` | `main.py:20336` |
| `events/chargeTimerPeriod` | `charge_timer_period` | `qmc.chargeTimerPeriod` | 0 | `main.py:18249` | `main.py:20337` |
| `events/autoCharge` | `auto_charge` | `qmc.autoChargeFlag` | True | `main.py:18250` | `main.py:20338` |
| `events/autoDrop` | `auto_drop` | `qmc.autoDropFlag` | True | `main.py:18251` | `main.py:20339` |
| `events/autoChargeMode` | `auto_charge_mode` | `qmc.autoChargeMode` | 0 | `main.py:18252` | `main.py:20340` |
| `events/autoDropMode` | `auto_drop_mode` | `qmc.autoDropMode` | 0 | `main.py:18253` | `main.py:20341` |
| `events/markTP` | `mark_tp` | `qmc.markTPflag` | True | `main.py:18254` (`markTP`) | `main.py:20342` |
| `ExtrasMoreInfo/showmet` | `show_met` | `qmc.showmet` | False | `main.py:19486` | `main.py:21163` |
| `ExtrasMoreInfo/showtimeguide` | `show_time_guide` | `qmc.showtimeguide` | True | `main.py:19494` | `main.py:21166` |

The legacy key `events/autoChargeDrop` (`main.py:18245-18246`) is read when present: it sets both
auto marks, and `autoCharge` and `autoDrop` override it when they are stored (`main.py:18250-18251`).
The port does the same.

`AppSettings` in `artisan-settings` already has `events/eventsbuttonflag`, `eventsshowflag`,
`clampEvents`, `eventslabelschars` and `showeventsonbt` with the same defaults. The app should read
those through `EventsConfig` or keep the two in step, not write them from two places.

### Behaviour

- The Config tab edits a draft. The Type names on the Buttons and Sliders tabs show the typed text
  as it is typed. A blank name shows the name in use.
- Apply (`EventsEditorView::apply_config`): the draft is normalised (below), and the names are
  applied only if none is blank. A blank name keeps the names in use and shows "Event type names must
  not be blank. The names in use are kept."; the draft keeps the typed text. The other values are
  applied even then. This is `updatetypes` (`events.py:3757-3772`, `3799-3801`).
- Normalisation: label length 1 to 20, timer 0 to 60, and a mode other than 0 or 1 becomes 0. The
  Markers style is kept as stored. A style outside 0 to 4 shows blank and is kept until the combo is
  changed.
- Markers: position 0 is blank and turns events off with style 0. Positions 1 to 5 turn them on with
  style position minus 1. Snap is enabled for styles 2 to 4.
- Names are saved as Python saves them: `etypes` has five entries, a name equal to its default is
  `''` (the fixed `--` is always `''`), and the key is removed when all four names are defaults.
  Loading a `''` gives the default of its type, the alternative one when its `default_etypes_set`
  flag is set, and a missing key gives the defaults.
- Flags are stored as 0 or 1 on write. Any non-zero value reads as on.

### Python quirks (kept, or noted where the port differs)

1. A blank name stops the whole names part of `updatetypes`. The Type names are not saved, nothing is
   redrawn, and the dialog stays open (`events.py:3772`, the `close` at `3799` is inside the `if`,
   the `else` at `3800-3801` shows "Found empty event type box"). The port applies the other values
   and keeps the dialog open (the panel stays up). The message text is the port's.
2. A blank name reaches the session when the Buttons tab is entered. `tabSwitched` on index 1 calls
   `saveEventTypes` (`events.py:2138-2139`, `2125-2129`), which writes the four line edits with no
   check, so the blank goes into `qmc.etypes`. It stays there until Cancel (`restoreState` puts back
   `etypes`, `events.py:3602`) or until a save, where `''` is written and reads back as the
   default. The port has no tab-entry save: a blank name never reaches the applied names.
3. Cancel does not undo everything. `restoreState` (`events.py:3594-3620`) does not restore
   `clampEvents` (`events.py:3332-3338`), `renderEventsDescr` (`events.py:3348-3355`), `showmet`
   (`events.py:2062-2064`) or `showtimeguide` (`events.py:2079-2080`), which were applied live. They
   stay changed after Cancel. The port applies nothing before Apply, so Cancel reverts all of them.
4. Turning events off sets the style to 0 (`events.py:3404-3409`), so the previous style is not kept.
   The port does the same.
5. A stored style outside the combo shows blank and is saved unchanged until the combo is used
   (`events.py:344`, `QComboBox` ignores a position past the list). The port keeps the value.
6. The Snap box is disabled at start-up when the style is not 2 to 4 (`events.py:326-327`) and after
   a change when it is 0 or 1 (`events.py:3399-3402`). The two rules agree for every value the combo
   can store. The port uses one rule, `clamp_enabled`.
7. The auto-mark modes are saved from a combo that is only shown in expert mode
   (`events.py:1230-1238`, `updatetypes` saves them in any mode at `events.py:3768-3769`). A mode
   outside the combo is saved as 0 (`events.py:600`, `606`). The port keeps the same rule and shows
   the combos in every mode.
8. Spin box ranges: label length 1 to 20 (`events.py:320`), timer 0 to 60 (`events.py:584`). Python
   shows a stored value outside the range clamped and saves it clamped (`events.py:3757`, `3763`).
   The port clamps at load, so the same value is seen and written.
9. A stored `etypes` list shorter than four is kept short (`main.py:18226-18227`). `etypesf` only
   appends `--` when the list has four entries (`canvas.py:2633`, `2638`), so the list is then broken.
   The port fills the missing names with the defaults.
10. The default names are translated (`canvas.py:1415-1433`, `QApplication.translate`). The port keeps
    the English names. A name equal to the default is saved as `''`, so a translated install
    re-translates it on load. The app must translate the defaults itself; this is not done.
11. Blank and whitespace: the check is `len(text)`, not a stripped length (`events.py:3772`). A name of
    spaces is a name. The port does the same.
12. Show boxes toggle the flag (`changeShowEtypes`, `events.py:3392-3394`), which gives the checkbox
    state. The port sets the flag from the checkbox.
13. A stored `showEtypes` list shorter than five is kept as stored. The port fills the missing entries
    with `true`.
14. The Event Button box shows or hides the button at once (`events.py:3323-3330`, `aw.buttonEVENT`).
    The app must do that when Apply applies the flag. The port does not touch the app.
15. Annotations off clears the annotation positions (`events.py:3358-3366`, `l_annotations_dict`).
    Show on BT clears the event flag positions (`events.py:3368-3373`, `l_event_flags_dict`), and so
    does Markers off (`events.py:3404-3405`). The app must clear these caches when it applies the
    config. The port has no cache.
16. After a save, `updatetypes` rebuilds the mini-editor Type combo (`events.py:3759`), re-lays out the
    extra LCDs (`events.py:3790`), calls `establish_etypes` (`events.py:3792`) and restarts the
    Phidget manager (`events.py:3795`). The app must do the same for changed names.
17. The mode combos and the CHARGE and DROP timer boxes are disabled in viewer mode
    (`events.py:574`, `629-633`). The port has no viewer mode.

### Left out (not ported)

- The Default Buttons group (CHARGE, DRY, FCs, FCe, SCs, SCe, DROP, COOL: the visibility and the action
  of each), UNDO (`main_event_buttons_undo_enabled`) and the Sampling group (hidden outside expert
  mode at `events.py:1558` and `1564`). They are main-button settings, expert mode only, and not display settings.
- The viewer mode restrictions (item 17).
- Translations of the default names (item 10).
- The panel has not been looked at on screen. The headless egui tests draw all three tabs in light
  and dark mode.

### Wiring for artisan-gui (not done here)

- Keep an `EventsConfig` in the prefs (or load it with `EventsConfig::from_settings` from the
  `.aset`). Open the panel with `EventsEditorView::new(state, names).with_config(config)`, and pass the
  names too (`etype_names`, which the Config tab overrides on Apply).
- On `EventsEditorOutcome::Apply`, read `view.config()` next to the state, and store it with
  `write_settings`. Apply the items in the list of quirks 14 to 16 for anything that changed.
- Do not change `EventsEditorState` or `EventsEditorOutcome` to carry the config; see above.
- The Buttons and Sliders tabs need nothing more: they use the names as they are typed.

## Events Config in the app (artisan-gui)

The Buttons screen opens on the Config tab's values from the preferences (Artisan's `events/`
keys, written after `AppSettings` so the five keys both own end with the edited values):
![](docs/events_config.png). Apply keeps them with the palette. What uses them:
- the event type names: the Buttons and Sliders tabs, the Extras label placeholders `{0}`..`{3}`,
  and the `etypes` of a run's saved profile (with the fifth, `--`);
- auto CHARGE and auto DROP and their modes (1 sensitive, else standard), the CHARGE timer and its
  period, and mark TP: the recorder settings. A new run starts with them, and Apply changes them
  in a run in progress too, as Python's dialog sets the flags at once; the CHARGE timer is read
  at START, so it takes effect at the next START. The `autoCharge(...)`/`autoDrop(...)` commands
  still switch auto CHARGE and DROP during a run.
- the CHARGE timer: the session polls it before each sample (Python fires it from the event
  loop), and while it counts down the readout's Time cell is "CHARGE in" with the seconds left,
  `00:00` in the second it fires (`updateLCDtime`). Python colours the LCD red; the chrome here
  stays monochrome. The CHARGE button's action is not run on a timer CHARGE, as for auto CHARGE.
- mark TP: gates the recorder's TurningPoint event and the chart's TP mark, a hollow circle on BT
  labelled `TP mm:ss` where `findTP` puts it (`artisan_units::find_tp_index` over the markers,
  only for an index above 0, canvas.py:8306), for an opened profile and a live run alike.
  Python marks it live when the recorder recognizes TP and on each redraw with `findTP`; here the
  view is rebuilt each frame, so it is always the `findTP` one. Python writes `TP 0:50`
  (`stringfromseconds` without the leading zero); here `TP 00:50`, as the app's other times.

Kept and edited but not used yet: the event marker style, clamping, descriptions and label
length, annotations, Show on BT, the event button, MET and the time guide. The chart draws its own event lines and annotations (DESIGN.md).

## Statistics line modes 2 and 3 (energy)
`artisan-roast-properties::energy_line` ports the statistics line for `statisticsmode` 2
(total energy and CO2 of the batch) and 3 (energy and CO2 of the roast only). Modes 0 and 1 are
in `artisan-profile`'s `stats`. The app shows both (see "Palette rows and the statistics mode").

### Public API
- `energy_statistics_line(profile: &IndexMap<String, Value>, settings: &EnergySettings,
  opts: &EnergyLineOptions) -> Option<String>`.
- `EnergyLineOptions { show, mode: EnergyLineMode, result_unit: i64, locale: String,
  graph_font: i64, legacy_windows: bool, labels: EnergyLineLabels }`, default BTU, `en`, font 0,
  mode `Total`.
- `EnergyLineMode::{Total, Roast}` (statisticsmode 2, 3).
- `EnergyLineLabels { energy, co2, roast }`, default English texts "Energy", "CO2", "Roast".
- `energy.rs`: `py_pos` is now `pub(crate)` (Python list indexing, shared with the new module).

The labels are already translated. The energy and CO2 label get the subscript here; the Roast
label is taken as is (see the dijkstra quirk below).

### Behaviour
- `None` when the line is off (`show` false), when the roast has no CHARGE
  (`timeindex[0] <= -1`), when `result_unit` is out of range, or when the profile cannot be read
  into `EnergyProfile`. Python writes the default label in the first two cases (canvas.py:16022)
  and leaves the label unchanged on the index error (canvas.py:16024).
- The numbers come from `calc_energy_use(settings, profile, "")`, so the green weight is the
  profile's `weight[0]`, as `calcEnergyuse()` with no argument does (canvas.py:16475-16476).
- Mode 2 (canvas.py:15895-15956), left to right:
  `Energy: {BTU_batch in unit}{unit}  ({kWh/kg or Wh/kg})   CO2: {CO2 batch}{g|kg}  ({g/kg or kg/kg})`.
  The brackets are present only when the figure is positive.
- Mode 3 (canvas.py:15957-16018), left to right:
  `Roast {Energy}: {BTU_roast in unit}{unit}  ({kWh/kg or Wh/kg})    Roast {CO2}: {CO2_roast}{g|kg}  ({g/kg or kg/kg})`.
- Right to left (`ar`, `fa`, `he`), the unit precedes the number and the labels follow it, e.g.
  `(g/kg 397.5)  g795 :CO2   (kWh/kg 1.996)  BTU13624 :Energy` (mode 2) and
  `(g/kg 71.72)  g143.4 :CO₂ Roast    (Wh/kg 353)  kJ2542:Energy Roast` (mode 3). Both modes have
  their own spacing; the Rust code copies Python's strings for each.

### Python quirks (kept)
- **Mode 2 zeros keep their units.** Missing keys use `.get(key, 0)` (canvas.py:15904-15905,
  15945, 15948-15950), so an empty `energymetrics` shows `Energy: 0BTU   CO2: 0g`.
- **Mode 3 zeros are bare.** `energymetrics` is an empty dict when `calcEnergyuse` returns early
  for a profile with no time data (canvas.py:16376-16379) or hits an exception (canvas.py:16960-
  16961). Mode 3 then tests `'BTU_roast' in energymetrics` and `'CO2_roast' in energymetrics`
  (canvas.py:16008, 16010, 16012) and writes a bare `0` for CO2 (no unit): `Roast Energy: 0BTU    Roast CO₂: 0`.
  The energy unit is still appended (canvas.py:16017). The Rust `EnergyMetrics` is `None` in the
  same cases, which gives the same text.
- **One failure zeroes the whole line.** Any exception inside `calcEnergyuse` leaves the metrics
  empty, so the energy, the CO2 and the per-kg brackets all vanish (canvas.py:16960-16961). Examples:
  an unknown green weight unit at `weight_units.index` (canvas.py:16476) and an out of range load
  index. The Rust `calc_energy_use` reports the same as `metrics: None`.
- **Per-kg figures are rounded before the label.** `kwh_*_per_green_kg` is rounded to 3 decimals
  (canvas.py:16934-16935), and `co2_*_per_green_kg` likewise (canvas.py:16930-16931). So Wh/kg
  appears in whole Wh, and a value under 0.0005 kWh/kg disappears. Totals (`BTU_batch`,
  `BTU_roast`, `CO2_batch`, `CO2_roast`) are not rounded.
- **Per-kg figures need a green weight.** `bean_weight > 0` (canvas.py:16920-16929); a zero weight
  gives no brackets. A weight in lb or oz is converted to kg first (canvas.py:16476).
- **Unit switch thresholds.** Energy per kg is shown in Wh/kg when the kWh value is below 1 (the
  test is on kWh, value shown times 1000; canvas.py:15908-15917). CO2 per kg is shown in kg/kg from
  1000 g/kg (canvas.py:15927-15936). The batch and roast CO2 switch to kg at 1000 g on the raw
  value (canvas.py:15948-15950, 16010-16012). So 999.96 g prints as `1000g`, not `1kg`.
- **`scaleFloat2String`** (util.py:682-694): under 10, three decimals with trailing zeros removed,
  so `-0.0004` prints `-0`; 10 to 99.99 two decimals; 100 to 999.99 one decimal; 1000 and up no
  decimals, rounded half to even (`1000.5` gives `1000`, `1001.5` gives `1002`). A value that
  rounds up to 1000 prints as `1000`. A NaN prints as `nan` (Rust's own formatter prints `NaN`, so
  the port wraps it).
- **Unit from the setting, negatives count from the end.** `energyunits[energyresultunit_setup]`
  (canvas.py:15902, 15964). `-1` is `Wh`; an index past 5 raises, which keeps the old label
  (canvas.py:16024). The Rust `result_unit` is `i64`, Python indexing.
- **No CHARGE, or statistics off.** The guard is `statisticsflags[3] and timeindex[0] > -1`
  (canvas.py:15778). Outside it the default label is written (canvas.py:16022).
- **CO₂ subscript** (canvas.py:15899-15901, 15961-15963). `replace('CO2','CO₂')` (U+2082) only when
  `not (platform is Windows and int(release) < 10)` and `graphfont` is 0 or 3. On Windows with a
  release that is not a number, `int()` raises and the whole line update is dropped (canvas.py:16024).
  The Rust side takes `legacy_windows: bool` and does not reproduce that drop.
- **Roast label through unidecode.** Mode 3 passes the Roast label through
  `__dijkstra_to_ascii` (canvas.py:15965, 19345-19348), which applies `to_ascii` (unidecode,
  util.py:111) when `graphfont` is 1, 9 or 10. Mode 2 does not use it. Not ported: the caller
  must apply the conversion to `labels.roast` when those fonts are selected.
- **Spacing.** Mode 2 has three spaces between the groups and two before each bracket; mode 3 has
  four spaces between the groups and repeats the Roast word (canvas.py:15953-15955, 16015-16017).
  Right to left adds two spaces after each bracket (canvas.py:15919, 15938, 15982, 16001).
- `convertHeat` returns its input for `-1` (canvas.py:16337) and the unit mapping uses the first
  two letters (canvas.py:16355). Both are in `energy.rs` already.

### Tests
- `tests/reference/gen_energy_line_cases.py` extracts the mode 2 and 3 branch and the guard of
  `writecharacteristics` (canvas.py:15778, 15895, 15957) with `ast`, rewrites `set_xlabel(x)` to
  `return x`, and runs them on `calcEnergyuse` from `gen_energy_cases.py`. It writes
  `tests/fixtures/energy_line_expected.txt`: 212 cases across both modes, random burner, event,
  protocol and meter variations, zero and missing time data, zero weight, no CHARGE, all six
  result units (including -1, 6 and -7), `en`, `ar`, `fa`, `he` and `de`, graph fonts 0 to 10,
  and Linux, Windows 10, Windows 7 and Darwin. Coverage: 143 labels, 69 `None`, and 8 cases of
  `0BTU`.
- `tests/energy_line_reference.rs` compares the text exactly. Unit tests cover the subscript, NaN,
  unit thresholds and batch CO2 units.

### Wiring (artisan-gui, not edited here)
The app must pass the live state Python reads at redraw time, not values re-read from the file:
- `profile`: the `IndexMap` of the profile the chart shows (`profile.data`). It supplies timex,
  timeindex, the event lists, extra device curves, `weight`, and `roastbatchpos`.
- `settings`: the energy tab's `EnergySettings`. Python reads the live `self.*` attributes, so this
  must be the Roast Properties energy state and not a fresh `apply_profile`.
- `opts.show`: `statisticsflags[3]`; `opts.mode`: `statisticsmode` (2 or 3, from the palette row
  choice); `opts.result_unit`: `energyresultunit_setup` (main.py:18956; set from
  `roast_properties.py` lines 3546 and 4104); `opts.locale`: `locale_str`;
  `opts.graph_font`: `graphfont`; `opts.legacy_windows`: Windows and release below 10, computed
  once at start-up.
- `opts.labels`: "Energy", "CO2" and "Roast" translated in the UI language. The Roast label goes
  through the unidecode conversion when `graph_font` is 1, 9 or 10.
- Call it wherever `writecharacteristics` runs for these modes. On `None` show the default label
  (`default_xlabel_text`) when the line is off or there is no CHARGE. For an out of range unit,
  keep the previous label.

## CHARGE timer and mark TP (artisan-recorder)

Settings: `RecorderSettings::charge_timer` (Python `chargeTimerFlag`, default false),
`charge_timer_period: i64` (`chargeTimerPeriod`, seconds, default 0, UI range 0 to 60,
events.py `chargeTimerSpinner.setRange(0,60)`) and `mark_tp` (`markTPflag`, default true).

### Behaviour
- **Scheduling.** START with the timer on adds one fire at START + period (canvas.py:14004-14007,
  `QTimer.singleShot(period*1000, fireChargeTimer)`). The flag is read at START only. Each START
  adds its own fire. Nothing cancels a fire: not STOP, OFF, RESET, a manual CHARGE or its undo.
- **The fire.** `fireChargeTimer` (canvas.py:13885) sets `autoChargeIdx = max(1, len(timex))`
  without checking CHARGE, the flag or recording. It then queues `markCharge(False)`, which is a
  CHARGE press:
  - CHARGE set (button flat): undo. `autoChargeIdx = -1`, `timeindex[0] = -1`.
  - CHARGE not set: placed at `autoChargeIdx` if it is below the length, else at
    `autoChargeIdx - 1` (the newest stored reading), else nothing (canvas.py:14198-14206).
  - The event is `Set { Charge, index, auto: true }` or `Undone { Charge }`.
  - The timer is independent of `autoChargeFlag`. Once `autoChargeIdx` is non-zero the BT-break
    auto CHARGE is off for the roast (canvas.py:4891 requires `autoChargeIdx == 0`).
- **The countdown.** `updateLCDtime` (canvas.py:5656-5663): with the flag on, CHARGE unset and
  period != 0, the LCD shows `period - ts` while `period > ts`, `00:00` while
  `period <= ts < period + 1`, and the plain time after that. `ts` is seconds since START, because
  `timeclock` restarts at START (canvas.py:13929 `resetTimer`). `stringfromseconds` rounds half up
  (util.py:184), so 0.4 s left shows `00:00`.
- **TP mark.** `markTPflag` gates two things and nothing else:
  - `markTPTrigger` (canvas.py:14307-14308): an external trigger does nothing when off, not even
    setting the index.
  - `markTP` (canvas.py:14317): the chart annotation and "[TP] recorded" message. It draws only when
    recording, CHARGE is set, the index is inside the readings and BT is a proper temperature. The
    kaleido TP call (canvas.py:14341) is inside `markTP`, so it is gated too.
  - Also the saved-profile TP label (canvas.py:8306).
  - Not gated: TP recognition in `sample_processing` (canvas.py:4908-4915, 5140-5142) sets
    `TPalarmtimeindex` either way. The phase LCDs, auto DRY/FCs (canvas.py:4930, 4934), the alarm
    "after TP" offsets (canvas.py:5048-5049) and the AUC all use that index.

### Python quirks (mirrored unless marked)
- **A fire undoes a CHARGE that is already set** (canvas.py:14165-14175, the undo branch of
  `markCharge`). The timer is a second CHARGE press and nothing stops it. Mirrored. It is probably
  unintended. A user who presses CHARGE before the period loses that CHARGE at the period.
- **Period 0 with the timer on fires at once** (canvas.py:14005-14007 has no `> 0` guard around
  `singleShot`). With no reading yet, `markCharge` returns at canvas.py:14206 and leaves
  `autoChargeIdx = 1`. The BT-break auto CHARGE is then off for the roast, and a later manual CHARGE
  lands on index 1, not on the newest reading. Mirrored.
- **A fire after STOP does nothing but leaves a value behind** (canvas.py:14271
  `CHARGE: Scope is not recording`, and `autoChargeIdx` is set before that check). Rust drops the
  fire and sends no message. The stale `autoChargeIdx` is not kept: `start_recording` clears it
  (Python clears it in `reset()`, which runs at OnMonitor, canvas.py:12945, and at START when
  samples exist, canvas.py:14118).
- **A fire from an earlier START lands in the next recording** (no cancel, canvas.py:14007). Mirrored:
  pending fires survive STOP and START.
- **The flag is not checked when the fire runs** (canvas.py:13885-13892). Turning the timer off
  after START does not cancel it. Turning it on after START schedules nothing. Mirrored.
- **Countdown base.** The LCD and the fire share the START base, so the countdown matches the fire.
  Mirrored.
- **Colours** (for the app, not the recorder): START with period > 0 sets the LCD to
  `slowcoolingtimer` (red, canvas.py:14004-14006). A CHARGE with period > 0 sets it to `timer`
  (canvas.py:14216-14217).
- **The CHARGE button action runs on a timer CHARGE** (`eventactionx(buttonactions[0])`,
  canvas.py:14290, because `markCharge(False)` is called with `noaction=False`). Not in the
  recorder. The app must run the CHARGE event button action on a `Set { Charge, auto: true }` from
  `poll_charge_timer` or `push_sample`, if it runs event buttons for auto CHARGE.
- **TP index kept with the mark off.** Python keeps `TPalarmtimeindex` when `markTPflag` is off
  (see the TP mark section). Mirrored: `tp_index()` is set, and `TurningPoint` is not sent.
- **External trigger sets the index before recording** (canvas.py:14309-14310 sets
  `TPalarmtimeindex = len-1` with no recording check; `markTP` then draws only when recording).
  Mirrored in `trigger_tp`. The empty-readings case, which Python would store as -1, is not modelled.
- **Not changed.** The manual sample path (canvas.py:5140-5142) sets the TP without the
  temperature range that the sampler uses (canvas.py:4910-4912). `artisan-recorder` only ports the
  sampler path (`auto_detect`, with `tp_lo`/`tp_hi`), as before.

### Rust API
- `Recorder::poll_charge_timer(&mut self) -> Vec<RecorderEvent>`: fires the due timers and returns
  their events, plus any that fired during `stop_recording`. Call it about once a second while
  recording, so that CHARGE lands on the reading before the period ends (Python fires between
  readings).
- `Recorder::charge_timer_remaining(&self) -> Option<f64>`: the countdown in seconds, shown with
  rounding to whole seconds (`stringfromseconds`). `Some(0.0)` is the one-second window at the
  period. `None` means show the plain time since START.
- `Recorder::trigger_tp(&mut self) -> Option<RecorderEvent>`: the external TP trigger
  (`markTPTrigger`). Returns `TurningPoint` when the mark would be drawn.
- `push_sample` runs due timers before it stores the reading, so the CHARGE lands on the last
  reading stored before the fire, and it returns their events in `TickOutput::events`.
- `RecorderEvent::TurningPoint` is sent only with `mark_tp` on. The index is set either way.

### Tests
- `tests/charge_timer.rs` (23 rule tests): defaults; no fire with the timer off; one fire at the
  period on the last reading; undo of a set CHARGE; nothing before the first reading and the stale
  index 1; period 0; a fire after STOP; a fire from an earlier START; settings read at START; a fire
  due before STOP; the countdown; the TP trigger and mark-off; and a profile replay showing the
  sampler still recognizes the TP with `mark_tp` off, and the DRY/FCs events are unchanged.
- `tests/gen_timer_reference.py` runs `fireChargeTimer`, `markCharge`, `updateLCDtime`,
  `markTPTrigger` and `markTP` from canvas.py with ast and stubs (Qt, the app, the sampler). It
  writes `tests/fixtures/timer_reference.json` (5 fire scenarios, 3 countdown cases, 6 TP cases).
  Any exception in the extracted code fails the generator. `tests/timer_reference.rs` replays them.

### Wiring (artisan-gui, not edited here)
The app already persists `charge_timer`, `charge_timer_period` and `mark_tp` in
`artisan_ui_events::EventsConfig` (`charge_timer_period` clamped to 0 to 60). In
`app.rs` `new_session` (around line 509, where `auto_charge` is set) also set
`settings.charge_timer = events.charge_timer`, `settings.charge_timer_period = events.charge_timer_period`
and `settings.mark_tp = events.mark_tp`. In `live.rs` where the events are changed during a
session (around line 926), set the same fields on the live settings. Note that the timer reads
its settings at START, so a change mid-roast takes effect at the next START.
- Each UI tick while recording: call `poll_charge_timer()` and handle its events, the same way as
  the events in `TickOutput`.
- Display: while `charge_timer_remaining()` is `Some(v)`, show `stringfromseconds`-style `mm:ss`
  of `v` (`00:00` for `Some(0.0)`). Use the red `slowcoolingtimer` colour from START while the
  countdown runs and the normal timer colour after CHARGE. Otherwise show the normal time.
- Mark TP: draw the TP annotation only on `RecorderEvent::TurningPoint`, and hide the saved-profile
  TP label when `mark_tp` is off. The index from `tp_index()` is still valid for the phase LCDs.
- External TP trigger (device or MODBUS event): call `trigger_tp()` instead of setting the index.
- Run the CHARGE button action on timer CHARGE events, if the app runs event buttons for auto
  CHARGE (see the quirk above).

### Left out
- The `QTimer` itself: the app must poll, and there is no thread or timer in this crate.
- The "CHARGE: Scope is not recording" message, the status bar text and the colour changes
  (the app's job).
- The `autoChargeIdx` value left by a fire while not recording, which Python keeps until its next
  `reset()` (see the quirk above).
- `markTP` for the manual sample path (canvas.py:5140-5142 without the range check).

## Message history in the app (artisan-gui `message_log`)

The Log screen is Python's Message History dialog (logs.py `messageDlg`): the last 100 messages
(main.py:11509), each stamped `hh:mm:ss.zzz` when it appeared (main.py:11511), newest first with
its number, the newest highest (logs.py:147-150). It collects the live session's message line
(commands, alarms, PID notes) and the app's status line (errors, autosave, load and save
reports), each status text once when it changes. Python keeps errors apart in an error log of 500
(canvas.py:17559, the Error Log dialog); the app has one status line, so errors are in the one
history. Not ported: the Serial Log dialog (the device crates do not log their traffic) and the
version line of the Error Log.
