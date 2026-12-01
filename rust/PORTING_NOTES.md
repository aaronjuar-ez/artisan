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

- Uses egui's default font for now. To do: bundle Arimo (Arial-metric) per
  DESIGN.md.
- RoR is drawn in a band below the temperatures with its own labels. egui_plot
  has no independent second y-axis.
