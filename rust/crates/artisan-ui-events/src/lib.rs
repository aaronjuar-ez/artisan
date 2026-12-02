//! The extra event buttons and event sliders editor, an egui panel after Artisan's Events dialog
//! (`src/artisanlib/events.py`, `EventsDlg`), Buttons and Sliders tabs.
//!
//! * [`EventsEditorView`] is the panel. [`EventsEditorView::ui`] shows it and returns the
//!   [`EventsEditorOutcome`] the application acts on (Apply, Load, Save).
//! * [`EventsEditorState`] is what the panel edits and what Apply returns: a palette and the
//!   buttons per row. Build it from the palette the app loaded, see its docs.
//! * [`model`] holds the row operations and the slider coercions without egui, and [`labels`] the
//!   combo box choices and their stored codes.
//! * [`load_palette`] and [`save_palette`] read and write one palette of an `.apal` file.
//!
//! The panel edits a copy. Nothing reaches the application before Apply, and the crate does no
//! file dialogs and runs no action.

pub mod file;
pub mod labels;
pub mod model;
mod view;

pub use file::{load_palette, save_palette};
pub use model::{
    add_button, apal_text, button_value_text, coerce_slider, coerce_sliders, delete_button,
    insert_button, new_button, palette_from_apal_text, set_button_value_text, EventsEditorState,
    BUTTONS_PER_ROW_DEFAULT, BUTTONS_PER_ROW_MAX, BUTTONS_PER_ROW_MIN,
};
pub use view::{EventsEditorOutcome, EventsEditorView};
