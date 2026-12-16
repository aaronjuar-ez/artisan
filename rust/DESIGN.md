# Artisan (Rust) UI design

The interface follows Are.na's approach: be as default as possible so the
interface never gets in the way of the content. Here the content is the roast
curve and its numbers.

## Rules

- **Type**: one sans-serif family, Arial-like (Are.na uses Areal, a
  rebuilt Arial). Use egui's default proportional font, or bundle Arimo
  (Apache-2.0, metric-compatible with Arial). Two sizes only: body 13px and
  large readouts 28px. Use monospace digits for live values. Labels are
  sentence case. Never use bold for decoration.
- **Color**: near-white canvas `#FAFAFA`, white panels `#FFFFFF`, text
  `#222222`, secondary text `#999999`, hairlines `#E6E6E6`. The UI chrome is
  monochrome. Color appears only in data: ET red `#D9361E`, BT blue `#1F4FD6`,
  and RoR as lighter tints of the same hues. Dark mode inverts: canvas
  `#111111`, panels `#181818`, text `#E8E8E8`, hairlines `#2A2A2A`.
- **Shape**: no rounded corners, no shadows, no gradients. Separate things with
  1px hairlines or whitespace, never boxes inside boxes.
- **Buttons**: text plus a hairline border, no fill. On hover the border turns
  to text color. Active or toggled state is an inverted fill
  (text color background, canvas color text).
- **Layout**: generous whitespace on an 8px grid. The chart takes the space.
  One slim top bar holds the title and actions. One readout strip shows ET,
  BT, RoR and elapsed time as large numbers with small grey labels. Phase and
  statistics details live in a collapsible right column.
- **Chart**: no plot background fill, light hairline grid, axis labels in grey.
  Event markers are small grey vertical hairlines with an uppercase 10px
  label. No legend box; label curves inline at their right end.
- **Motion**: none beyond what is needed for live data.

Sources: Are.na, "Introducing Areal" (are.na/editorial/introducing-areal-are-nas-new-typeface);
third-party summary at webdesignhot.com/design.md/are-na (colors approximate).
