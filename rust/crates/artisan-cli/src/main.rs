//! `artisan` command-line tool: inspect and convert roast profiles.

use artisan_profile::{Profile, RoastEvent};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "artisan", version, about = "Inspect and convert Artisan roast profiles")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show a summary of a profile.
    Info { file: PathBuf },
    /// Convert between .alog, .json and .csv (chosen by file extension).
    Convert { input: PathBuf, output: PathBuf },
    /// Print the profile as an Artisan CSV export.
    Csv { file: PathBuf },
}

/// Formats seconds as `mm:ss`, rounding half up as Artisan does.
fn mmss(seconds: f64) -> String {
    let s = (seconds + 0.5).floor() as i64;
    let sign = if s < 0 { "-" } else { "" };
    let s = s.abs();
    format!("{sign}{:02}:{:02}", s / 60, s % 60)
}

fn info(p: &Profile) -> String {
    let timex = p.timex();
    let (et, bt) = (p.temp1(), p.temp2());
    let unit = p.mode();
    let mut out = String::new();
    let row = |out: &mut String, k: &str, v: &str| out.push_str(&format!("{k:<12}{v}\n"));
    row(&mut out, "Title", p.title());
    if let Some(d) = p.str_field("roastisodate") {
        let t = p.str_field("roasttime").unwrap_or("");
        row(&mut out, "Date", format!("{d} {t}").trim());
    }
    row(&mut out, "Mode", &format!("°{unit}"));
    row(&mut out, "Samples", &timex.len().to_string());
    let charge = p.event_index(RoastEvent::Charge).map(|i| timex[i]).unwrap_or(0.0);
    if let Some(drop) = p.event_index(RoastEvent::Drop) {
        row(&mut out, "Roast time", &mmss(timex[drop] - charge));
    }
    out.push('\n');
    out.push_str(&format!("{:<12}{:>8}{:>10}{:>10}\n", "Event", "Time", "ET", "BT"));
    for ev in RoastEvent::ALL {
        if let Some(i) = p.event_index(ev) {
            let t = |v: &[f64]| v.get(i).map(|x| format!("{x:.1}")).unwrap_or_default();
            out.push_str(&format!("{:<12}{:>8}{:>10}{:>10}\n", ev.label(), mmss(timex[i] - charge), t(&et), t(&bt)));
        }
    }
    if let Some(ph) = p.phases() {
        out.push('\n');
        out.push_str(&format!("{:<12}{:>8}{:>10}\n", "Phase", "Time", "Share"));
        for (name, secs, pct) in [
            ("Drying", ph.drying_s, ph.drying_pct),
            ("Maillard", ph.maillard_s, ph.maillard_pct),
            ("Development", ph.development_s, ph.development_pct),
        ] {
            out.push_str(&format!("{name:<12}{:>8}{:>9.0}%\n", mmss(secs), pct));
        }
    }
    let c = p.computed();
    let stats: [(&str, Option<f64>, &str); 5] = [
        ("Total RoR", c.total_ror, "°/min"),
        ("AUC", c.auc.map(|v| v as f64), ""),
        ("Weight loss", c.weight_loss, "%"),
        ("Volume gain", c.volume_gain, "%"),
        ("Yield", c.total_yield, " g"),
    ];
    if stats.iter().any(|s| s.1.is_some()) {
        out.push('\n');
        for (k, v, unit) in stats {
            if let Some(v) = v {
                out.push_str(&format!("{k:<12}{}{unit}\n", if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") }));
            }
        }
    }
    out
}

fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.cmd {
        Cmd::Info { file } => print!("{}", info(&Profile::load(&file)?)),
        Cmd::Csv { file } => print!("{}", Profile::load(&file)?.to_artisan_csv()?),
        Cmd::Convert { input, output } => {
            let p = Profile::load(&input)?;
            let text = match ext(&output).as_str() {
                "json" => p.to_json_string(),
                "alog" => p.to_alog_string(),
                "csv" => p.to_artisan_csv()?,
                other => return Err(format!("unsupported output format '.{other}'").into()),
            };
            std::fs::write(&output, text)?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("artisan: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmss_rounds_like_artisan() {
        assert_eq!(mmss(0.0), "00:00");
        assert_eq!(mmss(59.5), "01:00");
        assert_eq!(mmss(605.2), "10:05");
        assert_eq!(mmss(-30.0), "-00:30");
    }
}
