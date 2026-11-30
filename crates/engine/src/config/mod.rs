//! Versioned configuration: validation, migration, atomic saving with a
//! last-known-good backup, and untrusted profile import.
use crate::core::{new_id, ErrorCode, MidiError, Result};
use crate::engine::filter::FilterChain;
use crate::engine::graph::cyclic_routes;
use crate::engine::mapping::{validate_chain, MappingRule};
use crate::engine::route::Route;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: u64 = 1;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const FILE: &str = "config.json";
pub const BACKUP: &str = "config.backup.json";
pub const MAX_CONFIG_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_PROFILES: usize = 64;
pub const MAX_ROUTES: usize = 512;
pub const MAX_PORTS: usize = 128;
pub const MAX_PRESETS: usize = 256;
/// Windows MIDI 1.0 device names hold 31 characters.
pub const MAX_PORT_NAME: usize = 31;
pub const PROFILE_FORMAT: &str = "midi-hub-profile";

macro_rules! choice {
    ($name:ident { $first:ident $(, $rest:ident)* }) => {
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { #[default] $first $(, $rest)* }
    };
}
choice!(Theme { System, Light, Dark });
choice!(Motion { System, Reduced, Full });
choice!(FontFamily { SegoeUi, Calibri, Verdana, Georgia, Consolas });
choice!(TitleBar { System, Standard, Compact, Centered, Minimal, Tall, Quiet });
choice!(Side { Right, Left });
choice!(BackendChoice { Automatic, WindowsMidiServices, Legacy, ThirdParty });
choice!(Restore { Restore, StartPaused });

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: Theme,
    pub font_family: FontFamily,
    pub corner_radius_px: u8,
    pub title_bar: TitleBar,
    pub window_controls: Side,
    pub sidebar_collapsed: bool,
    pub close_to_tray: bool,
    pub close_notice_shown: bool,
    pub start_at_login: bool,
    pub start_minimized: bool,
    pub reduce_motion: Motion,
    pub max_sysex_bytes: u32,
    pub rate_limit_per_sec: u32,
    pub hop_limit: u8,
    pub monitor_enabled: bool,
    pub monitor_history: u32,
    pub monitor_rate_per_sec: u32,
    pub port_warning_threshold: u32,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: Theme::System,
            font_family: FontFamily::SegoeUi,
            corner_radius_px: 10,
            title_bar: TitleBar::System,
            window_controls: Side::Right,
            sidebar_collapsed: false,
            close_to_tray: true,
            close_notice_shown: false,
            start_at_login: false,
            start_minimized: false,
            reduce_motion: Motion::System,
            max_sysex_bytes: 65_536,
            rate_limit_per_sec: crate::engine::guard::DEFAULT_RATE_LIMIT,
            hop_limit: crate::engine::guard::DEFAULT_HOP_LIMIT,
            monitor_enabled: true,
            monitor_history: 2000,
            monitor_rate_per_sec: 1000,
            port_warning_threshold: 16,
            extra: Map::new(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> std::result::Result<(), String> {
        let within = |v: u32, lo: u32, hi: u32, what: &str| {
            if (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(format!("{what} must be {lo}-{hi}"))
            }
        };
        within(self.corner_radius_px as u32, 0, 24, "corner radius")?;
        within(self.max_sysex_bytes, 256, 1 << 20, "SysEx limit")?;
        within(self.rate_limit_per_sec, 100, 100_000, "flood limit")?;
        within(self.hop_limit as u32, 1, 128, "hop limit")?;
        within(self.monitor_history, 100, 20_000, "monitor history")?;
        within(self.monitor_rate_per_sec, 50, 10_000, "monitor rate")?;
        within(self.port_warning_threshold, 1, MAX_PORTS as u32, "port warning threshold")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PortDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub group: String,
    /// Recreate the port whenever MIDI Hub starts.
    pub persistent: bool,
    pub muted: bool,
}

pub fn validate_port_name(name: &str) -> std::result::Result<(), String> {
    if name.is_empty() || name.encode_utf16().count() > MAX_PORT_NAME {
        return Err(format!("port names are 1-{MAX_PORT_NAME} characters"));
    }
    if name.trim() != name || name.chars().any(char::is_control) {
        return Err("port names cannot start or end with spaces or contain control characters".into());
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub ports: Vec<PortDef>,
    pub routes: Vec<Route>,
    pub restore: Restore,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Profile {
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.id.is_empty() || self.id.len() > 80 {
            return Err("profile id is missing or too long".into());
        }
        if self.name.trim().is_empty() || self.name.chars().count() > 80 {
            return Err("profile name must be 1-80 characters".into());
        }
        if self.ports.len() > MAX_PORTS || self.routes.len() > MAX_ROUTES {
            return Err(format!("a profile holds at most {MAX_PORTS} ports and {MAX_ROUTES} routes"));
        }
        let (mut ids, mut names) = (HashSet::new(), HashSet::new());
        for p in &self.ports {
            validate_port_name(&p.name)?;
            if p.id.is_empty() || p.id.len() > 80 || p.id.contains(':') || !ids.insert(&p.id) {
                return Err("port ids must be unique".into());
            }
            if !names.insert(p.name.to_lowercase()) {
                return Err(format!("duplicate port name \"{}\"", p.name));
            }
            if p.description.len() > 500 || p.group.len() > 80 {
                return Err("port description or group is too long".into());
            }
        }
        let mut route_ids = HashSet::new();
        for r in &self.routes {
            r.validate().map_err(|e| format!("route \"{}\": {e}", r.name))?;
            if !route_ids.insert(&r.id) {
                return Err("route ids must be unique".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub filter: FilterChain,
    pub mappings: Vec<MappingRule>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BackendPreferences {
    pub selection: BackendChoice,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub schema_version: u64,
    pub app_version_created: String,
    pub active_profile_id: String,
    pub settings: Settings,
    pub backend_preferences: BackendPreferences,
    pub profiles: Vec<Profile>,
    pub presets: Vec<Preset>,
    /// Unknown fields from newer minor versions are preserved.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        let profile = Profile { id: new_id("profile"), name: "Default".into(), ..Default::default() };
        Config {
            schema_version: SCHEMA_VERSION,
            app_version_created: APP_VERSION.into(),
            active_profile_id: profile.id.clone(),
            settings: Settings::default(),
            backend_preferences: Default::default(),
            profiles: vec![profile],
            presets: vec![],
            extra: Map::new(),
        }
    }
}

impl Config {
    pub fn active(&self) -> &Profile {
        // Validation guarantees the active id exists.
        self.profiles.iter().find(|p| p.id == self.active_profile_id).unwrap_or(&self.profiles[0])
    }
    pub fn active_mut(&mut self) -> &mut Profile {
        let i = self.profiles.iter().position(|p| p.id == self.active_profile_id).unwrap_or(0);
        &mut self.profiles[i]
    }

    pub fn validate(&self) -> Result<()> {
        let bad = |m: String| MidiError::new(ErrorCode::ConfigInvalid, m);
        if self.schema_version != SCHEMA_VERSION {
            return Err(bad(format!("unsupported schema version {}", self.schema_version)));
        }
        self.settings.validate().map_err(bad)?;
        if self.profiles.is_empty() || self.profiles.len() > MAX_PROFILES {
            return Err(bad(format!("there must be 1-{MAX_PROFILES} profiles")));
        }
        let mut ids = HashSet::new();
        for p in &self.profiles {
            p.validate().map_err(bad)?;
            if !ids.insert(&p.id) {
                return Err(bad("profile ids must be unique".into()));
            }
        }
        if !ids.contains(&self.active_profile_id) {
            return Err(bad("the active profile does not exist".into()));
        }
        if self.presets.len() > MAX_PRESETS {
            return Err(bad(format!("at most {MAX_PRESETS} presets")));
        }
        for p in &self.presets {
            if p.name.trim().is_empty() || p.name.chars().count() > 80 {
                return Err(bad("preset name must be 1-80 characters".into()));
            }
            p.filter.validate().map_err(bad)?;
            validate_chain(&p.mappings).map_err(bad)?;
        }
        Ok(())
    }
}

/// Upgrade a raw document one version at a time. Version 1 is the first
/// published schema, so there are no earlier steps yet.
pub fn migrate(value: Value) -> Result<Value> {
    let fail = |m: String| Err(MidiError::new(ErrorCode::ConfigMigrationFailed, m));
    match value.get("schemaVersion").and_then(Value::as_u64) {
        Some(SCHEMA_VERSION) => Ok(value),
        Some(v) => fail(format!("schema version {v} is not supported by MIDI Hub {APP_VERSION}")),
        None => fail("the file has no schema version".into()),
    }
}

pub fn parse(text: &str) -> Result<Config> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| MidiError::new(ErrorCode::ConfigInvalid, format!("not valid JSON: {e}")))?;
    let config: Config = serde_json::from_value(migrate(value)?)
        .map_err(|e| MidiError::new(ErrorCode::ConfigInvalid, format!("unexpected structure: {e}")))?;
    config.validate()?;
    Ok(config)
}

/// Read a file, refusing anything larger than `limit` bytes.
pub fn read_limited(path: &Path, limit: u64) -> Result<String> {
    let err = |m: String| MidiError::new(ErrorCode::ConfigInvalid, m);
    let meta = fs::metadata(path).map_err(|e| err(format!("cannot read file: {e}")))?;
    if !meta.is_file() || meta.len() > limit {
        return Err(err(format!("not a file of at most {limit} bytes")));
    }
    fs::read_to_string(path).map_err(|e| err(format!("cannot read file: {e}")))
}

/// Write via a temporary file, flush, then replace the target.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let run = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    };
    run().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        MidiError::new(ErrorCode::ConfigWriteFailed, format!("could not write the file: {e}"))
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoadSource {
    Main,
    Backup,
    Default,
}

pub struct Loaded {
    pub config: Config,
    pub source: LoadSource,
    pub warning: Option<MidiError>,
}

/// Never destroys an unreadable file: it is copied aside before anything can
/// overwrite it.
pub fn load(dir: &Path) -> Loaded {
    let main = dir.join(FILE);
    let backup = dir.join(BACKUP);
    let mut warning = None;
    if main.exists() {
        match read_limited(&main, MAX_CONFIG_BYTES).and_then(|t| parse(&t)) {
            Ok(config) => return Loaded { config, source: LoadSource::Main, warning: None },
            Err(mut e) => {
                let aside: PathBuf = dir.join(format!("config.invalid-{}.json", crate::core::now_ms()));
                match fs::copy(&main, &aside) {
                    Ok(_) => {
                        e.message = format!(
                            "{} A copy was kept as {}.",
                            e.message,
                            aside.file_name().unwrap_or_default().to_string_lossy()
                        )
                    }
                    Err(c) => e.message = format!("{} The file could not be copied aside: {c}.", e.message),
                }
                warning = Some(e);
            }
        }
    }
    if backup.exists() {
        match read_limited(&backup, MAX_CONFIG_BYTES).and_then(|t| parse(&t)) {
            Ok(config) => {
                let warning = warning.or_else(|| {
                    Some(MidiError::new(ErrorCode::ConfigInvalid, "The settings file was missing; the backup was loaded."))
                });
                return Loaded { config, source: LoadSource::Backup, warning };
            }
            Err(e) => warning = warning.or(Some(e)),
        }
    }
    Loaded { config: Config::default(), source: LoadSource::Default, warning }
}

/// Save atomically, keeping the previous valid file as the backup.
pub fn save(dir: &Path, config: &Config) -> Result<()> {
    config.validate()?;
    let main = dir.join(FILE);
    if let Ok(previous) = read_limited(&main, MAX_CONFIG_BYTES) {
        if parse(&previous).is_ok() {
            write_atomic(&dir.join(BACKUP), previous.as_bytes())?;
        }
    }
    let data = serde_json::to_vec_pretty(config).map_err(|e| MidiError::new(ErrorCode::ConfigWriteFailed, e.to_string()))?;
    write_atomic(&main, &data)
}

// -------------------------------------------------------- import / export ----

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileFile {
    pub format: String,
    pub version: u32,
    pub profile: Profile,
}

pub fn export_profile(profile: &Profile) -> Result<String> {
    serde_json::to_string_pretty(&ProfileFile { format: PROFILE_FORMAT.into(), version: 1, profile: profile.clone() })
        .map_err(|e| MidiError::new(ErrorCode::ConfigWriteFailed, e.to_string()))
}

/// Parse an untrusted export. The result has fresh ids and no inherited loop
/// acknowledgements; routes on a loop arrive disabled. Nothing is applied.
pub fn parse_import(text: &str) -> Result<(Profile, Vec<String>)> {
    let bad = |m: String| MidiError::new(ErrorCode::ProfileImportRejected, m);
    if text.len() > MAX_IMPORT_BYTES {
        return Err(bad("the file is larger than 2 MB".into()));
    }
    let file: ProfileFile = serde_json::from_str(text).map_err(|e| bad(format!("not a MIDI Hub profile: {e}")))?;
    if file.format != PROFILE_FORMAT || file.version != 1 {
        return Err(bad("unsupported profile format or version".into()));
    }
    let mut p = file.profile;
    p.validate().map_err(bad)?;
    p.id = new_id("profile");
    let mut warnings = vec![];
    for r in &mut p.routes {
        r.id = new_id("route");
        r.allow_cycle = false;
    }
    let cyclic = cyclic_routes(&p.routes);
    for r in p.routes.iter_mut().filter(|r| cyclic.contains(&r.id)) {
        r.enabled = false;
        warnings.push(format!("Route \"{}\" is part of a loop and was imported disabled.", r.name));
    }
    Ok((p, warnings))
}
