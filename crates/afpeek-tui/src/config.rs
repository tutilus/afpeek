//! Settings: defaults, then `config.toml`, then command-line options.
//!
//! A bad file never stops afpeek: each wrong setting is reported and keeps its
//! default, the others still apply.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use afpeek_core::{Case, CodePage};

use crate::{detail::TextColumn, view::View};

/// Settings, with their defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub case: Case,
    pub max_matches: usize,
    pub code_page: CodePage,
    /// Hex view text column at startup.
    pub ascii: bool,
    /// Labeled boxes under the bytes of the hex view at startup.
    pub boxes: bool,
    /// Center at startup.
    pub view: View,
    /// The tree and the bottom panel, shown at startup.
    pub tree: bool,
    pub panel: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            case: Case::Smart,
            max_matches: 100_000,
            code_page: CodePage::Cp500,
            ascii: false,
            boxes: true,
            view: View::Summary,
            tree: true,
            panel: true,
        }
    }
}

/// Written by `--print-config`, and documented in the README.
pub const EXAMPLE: &str = r#"# afpeek configuration: ~/.config/afpeek/config.toml

[search]
# smart: case ignored unless the text holds an uppercase letter
# sensitive, insensitive. A search may override it with \c or \C.
case = "smart"
# Matches kept; the search stops beyond.
max_matches = 100000

[display]
# EBCDIC code page: cp500, cp037.
code_page = "cp500"
# Text column of the hex view at startup: ebcdic, ascii.
text_column = "ebcdic"
# Labeled boxes under the bytes of the hex view at startup: true, false.
boxes = true
# Center of the screen at startup: summary, records, raw.
view = "summary"
# The tree beside it, the panel of details below it, at startup: true, false.
tree = true
panel = true
"#;

impl Config {
    pub fn text_column(&self) -> TextColumn {
        if self.ascii {
            TextColumn::Ascii
        } else {
            TextColumn::Ebcdic(self.code_page)
        }
    }

    /// `afpeek/config.toml` under the directory given by [`config_dir`].
    pub fn default_path() -> Option<PathBuf> {
        let dir = config_dir(|name| std::env::var_os(name), cfg!(windows))?;
        Some(dir.join("afpeek").join("config.toml"))
    }

    /// Applies the file at `path`. A missing file is only reported if `required`.
    pub fn load(&mut self, path: &Path, required: bool) -> Vec<String> {
        match std::fs::read_to_string(path) {
            Ok(text) => self
                .apply(&text)
                .into_iter()
                .map(|w| format!("{}: {w}", path.display()))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => Vec::new(),
            Err(e) => vec![format!("{}: {e}", path.display())],
        }
    }

    /// Applies TOML settings, returning one warning per problem.
    pub fn apply(&mut self, text: &str) -> Vec<String> {
        let table: toml::Table = match text.parse() {
            Ok(t) => t,
            Err(e) => {
                let first = e.to_string().lines().next().unwrap_or_default().to_owned();
                return vec![format!("invalid TOML, defaults used: {first}")];
            }
        };
        let mut warnings = Vec::new();
        for (section, value) in &table {
            let Some(keys) = value.as_table() else {
                warnings.push(format!("[{section}] should be a table"));
                continue;
            };
            for (key, value) in keys {
                let name = format!("{section}.{key}");
                let text = value.as_str();
                let result = match (section.as_str(), key.as_str()) {
                    ("search", "case") => text.and_then(Case::from_name).map(|c| self.case = c),
                    ("search", "max_matches") => value
                        .as_integer()
                        .and_then(|n| usize::try_from(n).ok())
                        .filter(|&n| n > 0)
                        .map(|n| self.max_matches = n),
                    ("display", "code_page") => text
                        .and_then(CodePage::from_name)
                        .map(|cp| self.code_page = cp),
                    ("display", "text_column") => text
                        .and_then(parse_text_column)
                        .map(|ascii| self.ascii = ascii),
                    ("display", "boxes") => value.as_bool().map(|b| self.boxes = b),
                    ("display", "tree") => value.as_bool().map(|b| self.tree = b),
                    ("display", "panel") => value.as_bool().map(|b| self.panel = b),
                    ("display", "view") => text.and_then(View::from_name).map(|v| self.view = v),
                    _ => {
                        warnings.push(format!("unknown setting {name}"));
                        continue;
                    }
                };
                if result.is_none() {
                    warnings.push(format!("invalid {name} = {}, default kept", show(value)));
                }
            }
        }
        warnings
    }
}

/// A value as written in TOML, for warnings.
fn show(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => format!("{s:?}"),
        toml::Value::Integer(n) => n.to_string(),
        toml::Value::Float(f) => f.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        other => format!("a {}", other.type_str()),
    }
}

fn parse_text_column(name: &str) -> Option<bool> {
    match name.to_ascii_lowercase().as_str() {
        "ebcdic" => Some(false),
        "ascii" => Some(true),
        _ => None,
    }
}

fn parse_switch(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "on" | "true" => Some(true),
        "off" | "false" => Some(false),
        _ => None,
    }
}

/// `$XDG_CONFIG_HOME`, then `%APPDATA%` on Windows, then `~/.config`; empty variables are ignored.
fn config_dir(var: impl Fn(&str) -> Option<OsString>, windows: bool) -> Option<PathBuf> {
    let var = |name| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("XDG_CONFIG_HOME")
        .or_else(|| windows.then(|| var("APPDATA")).flatten())
        .or_else(|| var("HOME").map(|h| h.join(".config")))
}

pub const USAGE: &str = "\
usage: afpeek [options] <file.afp>

options:
  --config <path>        configuration file (default: ~/.config/afpeek/config.toml,
                         %APPDATA%\\afpeek\\config.toml on Windows)
  --no-config            ignore the configuration file
  --print-config         print an example configuration and exit
  --case <mode>          smart, sensitive or insensitive
  --code-page <name>     cp500 or cp037
  --text <encoding>      hex view text column: ebcdic or ascii
  --boxes <on|off>       labeled boxes under the bytes of the hex view
  --view <name>          center at startup: summary, records or raw
  --tree <on|off>        show the tree at startup
  --panel <on|off>       show the panel of details at startup
  --max-matches <n>      matches kept per search
  -V, --version          print the version and exit
  -h, --help             this help";

/// What the command line asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub file: Option<String>,
    /// `Some(None)`: `--no-config`.
    pub config: Option<Option<PathBuf>>,
    pub help: bool,
    pub version: bool,
    pub print_config: bool,
    /// Settings given as options, applied over the file's.
    overrides: Vec<(String, String)>,
}

impl Args {
    /// Parses options (`--name value` or `--name=value`) and the file.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut out = Args::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((n, v)) if n.starts_with("--") => (n.to_owned(), Some(v.to_owned())),
                _ => (arg.clone(), None),
            };
            let mut value = || {
                inline
                    .clone()
                    .or_else(|| args.next())
                    .ok_or(format!("{name} needs a value"))
            };
            match name.as_str() {
                "-h" | "--help" => out.help = true,
                "-V" | "--version" => out.version = true,
                "--print-config" => out.print_config = true,
                "--no-config" => out.config = Some(None),
                "--config" => out.config = Some(Some(PathBuf::from(value()?))),
                "--case" | "--code-page" | "--text" | "--boxes" | "--max-matches" | "--view"
                | "--tree" | "--panel" => out.overrides.push((name.clone(), value()?)),
                s if s.starts_with('-') && s.len() > 1 => {
                    return Err(format!("unknown option {s}"));
                }
                _ if out.file.is_some() => return Err(format!("unexpected argument {arg}")),
                _ => out.file = Some(arg),
            }
        }
        Ok(out)
    }

    /// Applies options over `config`; unlike the file, a bad value is an error.
    pub fn apply(&self, config: &mut Config) -> Result<(), String> {
        for (name, value) in &self.overrides {
            let bad = || format!("invalid {name} {value}");
            match name.as_str() {
                "--case" => config.case = Case::from_name(value).ok_or_else(bad)?,
                "--code-page" => config.code_page = CodePage::from_name(value).ok_or_else(bad)?,
                "--text" => config.ascii = parse_text_column(value).ok_or_else(bad)?,
                "--boxes" => config.boxes = parse_switch(value).ok_or_else(bad)?,
                "--tree" => config.tree = parse_switch(value).ok_or_else(bad)?,
                "--panel" => config.panel = parse_switch(value).ok_or_else(bad)?,
                "--view" => config.view = View::from_name(value).ok_or_else(bad)?,
                "--max-matches" => {
                    config.max_matches = value.parse().ok().filter(|&n| n > 0).ok_or_else(bad)?
                }
                _ => unreachable!("checked by parse"),
            }
        }
        Ok(())
    }

    /// The configuration: defaults, the file (unless `--no-config`), then options.
    /// Returns warnings about the file.
    pub fn config(&self) -> Result<(Config, Vec<String>), String> {
        let mut config = Config::default();
        let warnings = match &self.config {
            Some(None) => Vec::new(),
            Some(Some(path)) => config.load(path, true),
            None => Config::default_path().map_or_else(Vec::new, |p| config.load(&p, false)),
        };
        self.apply(&mut config)?;
        Ok((config, warnings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        Args::parse(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn example_is_the_default() {
        let mut config = Config::default();
        assert!(config.apply(EXAMPLE).is_empty());
        assert_eq!(config, Config::default());
    }

    #[test]
    fn file_settings_apply() {
        let mut config = Config::default();
        let warnings = config.apply(
            "[search]\ncase = \"Sensitive\"\nmax_matches = 50\n\
             [display]\ncode_page = \"cp037\"\ntext_column = \"ascii\"\nboxes = false\nview = \"raw\"\ntree = false\npanel = false\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            config,
            Config {
                case: Case::Sensitive,
                max_matches: 50,
                code_page: CodePage::Cp037,
                ascii: true,
                boxes: false,
                view: View::Raw,
                tree: false,
                panel: false,
            }
        );
        assert_eq!(config.text_column(), TextColumn::Ascii);
    }

    #[test]
    fn bad_settings_keep_their_default_and_others_apply() {
        let mut config = Config::default();
        let warnings = config.apply(
            "colour = 1\n[search]\ncase = \"smartcase\"\nmax_matches = 0\nregex = true\n\
             [display]\ncode_page = \"cp037\"\nboxes = \"no\"\n",
        );
        assert_eq!(
            warnings,
            [
                "[colour] should be a table",
                "invalid display.boxes = \"no\", default kept",
                "invalid search.case = \"smartcase\", default kept",
                "invalid search.max_matches = 0, default kept",
                "unknown setting search.regex",
            ]
        );
        assert_eq!(config.case, Case::Smart);
        assert_eq!(config.code_page, CodePage::Cp037);
    }

    #[test]
    fn invalid_toml_keeps_defaults() {
        let mut config = Config::default();
        let warnings = config.apply("[search\ncase = 1");
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].starts_with("invalid TOML, defaults used"),
            "{warnings:?}"
        );
        assert_eq!(config, Config::default());
    }

    #[test]
    fn files_missing_or_unreadable() {
        let dir = std::env::temp_dir().join(format!("afpeek-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("missing.toml");
        let mut config = Config::default();
        assert!(config.load(&missing, false).is_empty());
        let warnings = config.load(&missing, true);
        assert!(warnings[0].starts_with(&missing.display().to_string()));

        let file = dir.join("config.toml");
        std::fs::write(&file, "[search]\ncase = \"insensitive\"\n").unwrap();
        let parsed = args(&["--config", file.to_str().unwrap(), "f.afp"]).unwrap();
        let (config, warnings) = parsed.config().unwrap();
        assert!(warnings.is_empty());
        assert_eq!(config.case, Case::Insensitive);
        // Options win over the file.
        let parsed = args(&["--config", file.to_str().unwrap(), "--case=smart", "f.afp"]).unwrap();
        assert_eq!(parsed.config().unwrap().0.case, Case::Smart);
        // --no-config ignores it.
        let parsed = args(&["--no-config", "f.afp"]).unwrap();
        assert_eq!(parsed.config().unwrap().0, Config::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn config_dir_by_platform() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                vars.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let all = env(&[("XDG_CONFIG_HOME", "x"), ("APPDATA", "a"), ("HOME", "h")]);
        assert_eq!(config_dir(all, true), Some(PathBuf::from("x")));
        let no_xdg = env(&[("XDG_CONFIG_HOME", ""), ("APPDATA", "a"), ("HOME", "h")]);
        assert_eq!(config_dir(no_xdg, true), Some(PathBuf::from("a")));
        assert_eq!(
            config_dir(no_xdg, false),
            Some(Path::new("h").join(".config"))
        );
        assert_eq!(config_dir(env(&[]), true), None);
    }

    #[test]
    fn command_line() {
        let parsed = args(&[
            "--text",
            "ascii",
            "--max-matches=10",
            "--boxes=off",
            "--view=navigate",
            "--tree=off",
            "f.afp",
        ])
        .unwrap();
        assert_eq!(parsed.file.as_deref(), Some("f.afp"));
        let mut config = Config::default();
        parsed.apply(&mut config).unwrap();
        assert!(config.ascii);
        assert!(!config.boxes);
        assert_eq!(config.max_matches, 10);
        assert_eq!(config.view, View::Records);
        assert!(!config.tree && config.panel);

        assert_eq!(args(&["--case"]), Err("--case needs a value".into()));
        assert_eq!(
            args(&["--colour", "x"]),
            Err("unknown option --colour".into())
        );
        assert_eq!(
            args(&["a.afp", "b.afp"]),
            Err("unexpected argument b.afp".into())
        );
        let parsed = args(&["--code-page", "cp1047", "f.afp"]).unwrap();
        assert_eq!(
            parsed.apply(&mut Config::default()),
            Err("invalid --code-page cp1047".into())
        );
        assert!(args(&["-h"]).unwrap().help);
        assert!(args(&["--version"]).unwrap().version);
    }
}
