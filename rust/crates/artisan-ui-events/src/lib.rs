//! The extra event buttons and event sliders editor, an egui panel after Artisan's Events dialog
//! (`src/artisanlib/events.py`, `EventsDlg`): the Config, Buttons and Sliders tabs.
//!
//! * [`EventsEditorView`] is the panel. [`EventsEditorView::ui`] shows it and returns the
//!   [`EventsEditorOutcome`] the application acts on (Apply, Load, Save).
//! * [`EventsEditorState`] is what the panel edits and what Apply returns: a palette and the
//!   buttons per row. Build it from the palette the app loaded, see its docs.
//! * [`EventsConfig`] is the Config tab: the event type names and the event display and
//!   annotation settings. After Apply, [`EventsEditorView::config`] returns it as applied. Load
//!   it with [`EventsConfig::from_settings`] and store it with [`EventsConfig::write_settings`].
//! * [`model`] holds the row operations and the slider coercions without egui, [`config`] the
//!   Config values, and [`labels`] the combo box choices and their stored codes.
//! * [`load_palette`] and [`save_palette`] read and write one palette of an `.apal` file.
//!
//! The panel edits a copy. Nothing reaches the application before Apply, and the crate does no
//! file dialogs and runs no action.

pub mod config;
pub mod file;
pub mod labels;
pub mod model;
mod view;

pub use config::{
    bar_style_index, clamp_enabled, default_etype_names, etype_default, etype_names_are_storable,
    EventsConfig,
};
pub use file::{load_palette, save_palette};
pub use model::{
    add_button, apal_text, button_value_text, coerce_slider, coerce_sliders, delete_button,
    insert_button, new_button, palette_from_apal_text, set_button_value_text, EventsEditorState,
    BUTTONS_PER_ROW_DEFAULT, BUTTONS_PER_ROW_MAX, BUTTONS_PER_ROW_MIN,
};
pub use view::{EventsEditorOutcome, EventsEditorView};
