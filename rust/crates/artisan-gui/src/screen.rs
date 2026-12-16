//! Which screen the window shows. The roast view is the default and the only screen a
//! launch starts on; the three tools replace the chart area until Back returns to it.

/// A screen of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    /// The roast chart with the readout strip and events column.
    #[default]
    Roast,
    /// Roast properties of the current profile.
    Properties,
    /// Roast comparator.
    Compare,
    /// Profile designer.
    Designer,
    /// Software PID settings and on/off.
    Pid,
    /// Profile transposer: maps the loaded profile's events onto target times and temperatures.
    Transpose,
    /// Alarm table editor.
    Alarms,
    /// Event buttons and sliders editor.
    Events,
    /// Extra devices table.
    ExtraDevices,
    /// Message history.
    Log,
}

impl Screen {
    /// Name used in the tool bar and by the `ARTISAN_GUI_SCREEN` variable.
    pub fn label(self) -> &'static str {
        match self {
            Screen::Roast => "Roast",
            Screen::Properties => "Properties",
            Screen::Compare => "Compare",
            Screen::Designer => "Designer",
            Screen::Pid => "PID",
            Screen::Transpose => "Transposer",
            Screen::Alarms => "Alarms",
            Screen::Events => "Buttons",
            Screen::ExtraDevices => "Extras",
            Screen::Log => "Log",
        }
    }

    /// Whether this is one of the tool screens that replace the chart area.
    pub fn is_tool(self) -> bool {
        self != Screen::Roast
    }

    /// Reads a screen name from the `ARTISAN_GUI_SCREEN` variable. Unknown names give `None`.
    pub fn parse(text: &str) -> Option<Screen> {
        match text.trim().to_ascii_lowercase().as_str() {
            "roast" => Some(Screen::Roast),
            "properties" => Some(Screen::Properties),
            "compare" => Some(Screen::Compare),
            "designer" => Some(Screen::Designer),
            "pid" => Some(Screen::Pid),
            "transposer" => Some(Screen::Transpose),
            "alarms" => Some(Screen::Alarms),
            "buttons" | "events" => Some(Screen::Events),
            "extras" => Some(Screen::ExtraDevices),
            "log" | "messages" => Some(Screen::Log),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_on_the_roast_view() {
        assert_eq!(Screen::default(), Screen::Roast);
        assert!(!Screen::default().is_tool());
    }

    #[test]
    fn tools_replace_the_chart() {
        for screen in [Screen::Properties, Screen::Compare, Screen::Designer, Screen::Pid, Screen::Transpose] {
            assert!(screen.is_tool(), "{screen:?}");
        }
    }

    #[test]
    fn parses_names_for_the_variable() {
        assert_eq!(Screen::parse("compare"), Some(Screen::Compare));
        assert_eq!(Screen::parse(" Designer "), Some(Screen::Designer));
        assert_eq!(Screen::parse("PROPERTIES"), Some(Screen::Properties));
        assert_eq!(Screen::parse("roast"), Some(Screen::Roast));
        assert_eq!(Screen::parse("pid"), Some(Screen::Pid));
        assert_eq!(Screen::parse("Transposer"), Some(Screen::Transpose));
        assert_eq!(Screen::parse("settings"), None);
        assert_eq!(Screen::parse(""), None);
    }
}
