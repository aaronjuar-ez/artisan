//! Opening a profile file, either Artisan's own or a foreign roast log (Python `File > Import`).
//!
//! Python's `importExternal` passes the importer `etypesdefault`, `alt_etypesdefault`, the
//! default flavor labels and `eventsExternal2InternalValue`, then shows the result as an unsaved
//! profile. The web importers (RoastLog, RoastPATH, IKAWA URL) are not offered here: they
//! download pages, and the app does no network access for them.

use std::path::Path;

use artisan_importers::{cropster, giesen, loring, petroncini, roest, rubasse, stronghold, ImportOptions};
use artisan_profile::Profile;
use artisan_pyliteral::Value;
use artisan_units::events_external_to_internal_value;

/// The kind of file the path field loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileFormat {
    /// Artisan `.alog` or `.json`.
    #[default]
    Artisan,
    CropsterXls,
    GiesenCsv,
    LoringCsv,
    PetronciniCsv,
    RubasseCsv,
    RoestCsv,
    StrongholdXlsx,
}

impl FileFormat {
    pub const ALL: [FileFormat; 8] = [
        FileFormat::Artisan,
        FileFormat::CropsterXls,
        FileFormat::GiesenCsv,
        FileFormat::LoringCsv,
        FileFormat::PetronciniCsv,
        FileFormat::RubasseCsv,
        FileFormat::RoestCsv,
        FileFormat::StrongholdXlsx,
    ];

    /// Name in the format menu, as Python's import menu names it.
    pub fn label(self) -> &'static str {
        match self {
            FileFormat::Artisan => "Artisan",
            FileFormat::CropsterXls => "Cropster XLS",
            FileFormat::GiesenCsv => "Giesen CSV",
            FileFormat::LoringCsv => "Loring CSV",
            FileFormat::PetronciniCsv => "Petroncini CSV",
            FileFormat::RubasseCsv => "Rubasse CSV",
            FileFormat::RoestCsv => "ROEST CSV",
            FileFormat::StrongholdXlsx => "Stronghold XLSX",
        }
    }

    /// Placeholder for the path field.
    pub fn hint(self) -> &'static str {
        match self {
            FileFormat::Artisan => "/path/to/profile.alog",
            FileFormat::CropsterXls => "/path/to/export.xls",
            FileFormat::StrongholdXlsx => "/path/to/profile.xlsx",
            _ => "/path/to/log.csv",
        }
    }
}

/// Python `etypesdefault`, English.
const ETYPES_DEFAULT: [&str; 5] = ["Air", "Drum", "Damper", "Burner", "--"];
/// Python `alt_etypesdefault`, English.
const ALT_ETYPES_DEFAULT: [&str; 5] = ["Fan", "Drum", "Cooling", "Heater", "--"];

/// Reads `path` as `format`. Errors carry the text the app shows.
pub fn read(format: FileFormat, path: &Path) -> Result<Profile, String> {
    if format == FileFormat::Artisan {
        return Profile::load(path).map_err(|e| format!("Could not open {}: {e}", path.display()));
    }
    let etypes: Vec<String> = ETYPES_DEFAULT.iter().map(|s| s.to_string()).collect();
    let alt: Vec<String> = ALT_ETYPES_DEFAULT.iter().map(|s| s.to_string()).collect();
    let opts = ImportOptions {
        etypes_default: &etypes,
        alt_etypes_default: &alt,
        event_value: &events_external_to_internal_value,
    };
    let imported = match format {
        FileFormat::CropsterXls => cropster::import_file(path, &opts),
        FileFormat::GiesenCsv => giesen::import_file(path, &opts),
        FileFormat::LoringCsv => loring::import_file(path, &opts),
        FileFormat::PetronciniCsv => petroncini::import_file(path, &opts),
        FileFormat::RubasseCsv => rubasse::import_file(path, &opts),
        FileFormat::RoestCsv => roest::import_file(path, &opts),
        FileFormat::StrongholdXlsx => stronghold::import_file(path, &opts),
        FileFormat::Artisan => unreachable!("handled above"),
    };
    let fail = |e: &dyn std::fmt::Display| format!("Could not import {} as {}: {e}", path.display(), format.label());
    let map = imported.map_err(|e| fail(&e))?;
    Profile::from_value(Value::from_str_map(map)).map_err(|e| fail(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sanity(rel: &str) -> PathBuf {
        PathBuf::from(format!("{}/../../../src/test/sanity/data/{rel}", env!("CARGO_MANIFEST_DIR")))
    }

    #[test]
    fn every_importer_reads_its_sample() {
        for (format, rel) in [
            (FileFormat::CropsterXls, "cropster/export-roasts_PR-0001.xls"),
            (FileFormat::GiesenCsv, "giesen/Giesen_Profiler1.csv"),
            (FileFormat::LoringCsv, "loring/RST_LOG1.csv"),
            (FileFormat::PetronciniCsv, "petroncini/2021_4_30_17_56_49.csv"),
            (FileFormat::RubasseCsv, "rubasse/02.gua.300.217c.11m.csv"),
            (FileFormat::RoestCsv, "roest/Batch for Glosli - Batch 995.csv"),
            (FileFormat::StrongholdXlsx, "stronghold/profile_X1.xlsx"),
        ] {
            let p = read(format, &sanity(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
            assert!(p.timex().len() > 10, "{rel}: {} samples", p.timex().len());
            assert_eq!(p.timex().len(), p.temp2().len(), "{rel}");
        }
    }

    #[test]
    fn artisan_format_loads_alog() {
        let path = PathBuf::from(format!("{}/../../../src/test/data/profile1.alog", env!("CARGO_MANIFEST_DIR")));
        assert_eq!(read(FileFormat::Artisan, &path).unwrap().title(), "Guji Shakiso");
    }

    #[test]
    fn wrong_format_is_an_error_naming_it() {
        let err = read(FileFormat::GiesenCsv, &sanity("cropster/export-roasts_PR-0001.xls")).unwrap_err();
        assert!(err.contains("as Giesen CSV"), "{err}");
        let err = read(FileFormat::LoringCsv, Path::new("/nonexistent.csv")).unwrap_err();
        assert!(err.starts_with("Could not import /nonexistent.csv"), "{err}");
    }
}
