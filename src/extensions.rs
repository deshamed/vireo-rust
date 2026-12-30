//! Browser extensions: manifest validation, safe page URLs, and the small
//! metadata file that remembers where each unpacked extension lives (its
//! popup/options pages and folder). The engine (WebView2 on Windows) keeps the
//! loaded extension itself; this file only adds what its API does not tell us.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const EXTENSIONS_FILE: &str = "extensions.json";
/// WebView2 introduced `ICoreWebView2Profile7` (browser extensions) in this runtime.
pub const MIN_WEBVIEW2: &str = "120.0.2210.55";
pub const MAX_EXTENSIONS: usize = 64;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// What we remember about an extension between starts. The engine supplies its
/// current name and enabled state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionMeta {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// The unpacked extension folder that the person chose.
    pub folder: String,
    /// Relative paths inside that folder, empty when the extension has no such page.
    #[serde(default)]
    pub popup: String,
    #[serde(default)]
    pub options: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionStore {
    #[serde(default)]
    pub extensions: Vec<ExtensionMeta>,
}

impl ExtensionStore {
    pub fn load(path: &Path) -> Self {
        fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok()).unwrap_or_default().sanitized()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(&self.clone().sanitized()).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, path)
    }

    /// Drop anything that could not be used safely and keep one entry per id/folder.
    pub fn sanitized(mut self) -> Self {
        let mut seen_ids = HashSet::new();
        let mut seen_folders = HashSet::new();
        let mut out = Vec::new();
        for mut meta in self.extensions.drain(..) {
            meta.id = meta.id.trim().to_ascii_lowercase();
            meta.folder = meta.folder.trim().to_string();
            meta.name = meta.name.trim().chars().take(80).collect();
            meta.popup = sanitize_page(&meta.popup).unwrap_or_default();
            meta.options = sanitize_page(&meta.options).unwrap_or_default();
            if !id_valid(&meta.id) || meta.folder.is_empty() || meta.folder.len() > 1024 {
                continue;
            }
            let folder_key = folder_key(&meta.folder);
            if !seen_ids.insert(meta.id.clone()) || !seen_folders.insert(folder_key) {
                continue;
            }
            out.push(meta);
            if out.len() >= MAX_EXTENSIONS {
                break;
            }
        }
        Self { extensions: out }
    }

    pub fn get(&self, id: &str) -> Option<&ExtensionMeta> {
        self.extensions.iter().find(|meta| meta.id.eq_ignore_ascii_case(id))
    }

    /// Add or replace the entry for `meta`'s id.
    pub fn upsert(&mut self, meta: ExtensionMeta) {
        self.extensions.retain(|old| !old.id.eq_ignore_ascii_case(&meta.id));
        self.extensions.push(meta);
        *self = std::mem::take(self).sanitized();
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.extensions.len();
        self.extensions.retain(|meta| !meta.id.eq_ignore_ascii_case(id));
        self.extensions.len() != before
    }

    /// Keep only entries whose folder still holds a manifest. A valid folder
    /// stays even when an engine list is older than a recent add elsewhere.
    pub fn retain_existing_folders(&mut self) -> bool {
        let before = self.extensions.len();
        self.extensions.retain(|meta| Path::new(&meta.folder).join("manifest.json").is_file());
        self.extensions.len() != before
    }
}

/// A comparable key for a folder path: canonical when it exists, else the trimmed text.
pub fn folder_key(folder: &str) -> String {
    let canonical = fs::canonicalize(folder).unwrap_or_else(|_| std::path::PathBuf::from(folder));
    let text = canonical.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.trim_start_matches(r"\\?\").to_ascii_lowercase()
    } else {
        text
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub popup: String,
    pub options: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestError {
    Missing,
    Unreadable,
    InvalidJson,
    UnsupportedVersion,
    MissingName,
    UnsafePath,
}

impl ManifestError {
    /// Locale key under `settings.extensions`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Missing => "settings.extensions.errNoManifest",
            Self::Unreadable => "settings.extensions.errUnreadable",
            Self::InvalidJson => "settings.extensions.errBadManifest",
            Self::UnsupportedVersion => "settings.extensions.errUnsupportedVersion",
            Self::MissingName => "settings.extensions.errMissingName",
            Self::UnsafePath => "settings.extensions.errUnsafePath",
        }
    }
}

/// Read and validate `<folder>/manifest.json`. The folder must be a real folder.
pub fn read_manifest(folder: &Path) -> Result<Manifest, ManifestError> {
    if !folder.is_dir() {
        return Err(ManifestError::Missing);
    }
    let file = folder.join("manifest.json");
    let meta = fs::metadata(&file).map_err(|_| ManifestError::Missing)?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES {
        return Err(ManifestError::Unreadable);
    }
    let bytes = fs::read(&file).map_err(|_| ManifestError::Unreadable)?;
    let text = String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes));
    let json: Value = serde_json::from_str(&text).map_err(|_| ManifestError::InvalidJson)?;
    manifest_from_json(&json, folder.file_name().and_then(|n| n.to_str()).unwrap_or("Extension"))
}

fn manifest_from_json(json: &Value, folder_name: &str) -> Result<Manifest, ManifestError> {
    let version = json.get("manifest_version").and_then(Value::as_u64).unwrap_or(0);
    if version != 2 && version != 3 {
        return Err(ManifestError::UnsupportedVersion);
    }

    let raw_name = match json.get("name") {
        Some(Value::String(name)) if !name.trim().is_empty() => name.trim(),
        _ => return Err(ManifestError::MissingName),
    };
    // Localized names (`__MSG_extName__`) are resolved by the engine. Until then,
    // and for the metadata file, the folder name is a safe readable label.
    let name: String = if raw_name.starts_with("__MSG_") {
        folder_name.to_string()
    } else {
        raw_name.to_string()
    }
    .chars()
    .take(80)
    .collect();
    if name.trim().is_empty() {
        return Err(ManifestError::MissingName);
    }

    let popup = first_page(json, &[
        &["action", "default_popup"],
        &["browser_action", "default_popup"],
        &["page_action", "default_popup"],
    ])?;
    let options = first_page(json, &[&["options_ui", "page"], &["options_page"]])?;
    Ok(Manifest { name, popup, options })
}

fn first_page(json: &Value, paths: &[&[&str]]) -> Result<String, ManifestError> {
    for path in paths {
        let mut value = json;
        for part in *path {
            let Some(next) = value.get(*part) else {
                value = &Value::Null;
                break;
            };
            value = next;
        }
        if value.is_null() {
            continue;
        }
        let Some(raw) = value.as_str() else {
            return Err(ManifestError::UnsafePath);
        };
        if raw.trim().is_empty() {
            continue;
        }
        return sanitize_page(raw).ok_or(ManifestError::UnsafePath);
    }
    Ok(String::new())
}

/// Normalise a page path that is relative to the extension root. Anything that
/// could leave the extension folder, point to another host, or smuggle a query
/// or fragment is refused.
pub fn sanitize_page(raw: &str) -> Option<String> {
    let text = raw.trim().replace('\\', "/");
    if text.is_empty() || text.len() > 240 || text.starts_with('/') || text.starts_with("//") {
        return None;
    }
    if text.contains(':') || text.contains('?') || text.contains('#') || text.contains('\0') {
        return None;
    }
    let mut parts = Vec::new();
    for segment in text.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.chars().any(|c| c.is_control()) {
            return None;
        }
        parts.push(segment);
    }
    if parts.is_empty() { None } else { Some(parts.join("/")) }
}

/// Chrome extension ids are 32 letters from `a` to `p`.
pub fn id_valid(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// The only way Vireo opens an extension page: a checked id plus a relative page
/// path that was stored from the extension's own manifest.
pub fn page_url(id: &str, page: &str) -> Option<String> {
    if !id_valid(id) {
        return None;
    }
    let page = sanitize_page(page)?;
    Some(format!("chrome-extension://{id}/{page}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("vireo-ext-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn manifest_version_3_reads_action_and_options_ui() {
        let dir = temp_dir("mv3");
        fs::write(
            dir.join("manifest.json"),
            r#"{
              "manifest_version": 3,
              "name": "Tab Notes",
              "version": "1.0",
              "action": { "default_popup": "./popup.html" },
              "options_ui": { "page": "pages/options.html" }
            }"#,
        )
        .unwrap();
        let manifest = read_manifest(&dir).unwrap();
        assert_eq!(manifest.name, "Tab Notes");
        assert_eq!(manifest.popup, "popup.html");
        assert_eq!(manifest.options, "pages/options.html");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_version_2_reads_browser_action_and_options_page() {
        let dir = temp_dir("mv2");
        // A UTF-8 BOM in front of the manifest must not break parsing.
        fs::write(
            dir.join("manifest.json"),
            [&[0xEFu8, 0xBB, 0xBF][..], br#"{"manifest_version":2,"name":"Old Tool","version":"1","browser_action":{"default_popup":"popup.html"},"options_page":"options.html"}"#].concat(),
        )
        .unwrap();
        let manifest = read_manifest(&dir).unwrap();
        assert_eq!(manifest.name, "Old Tool");
        assert_eq!(manifest.popup, "popup.html");
        assert_eq!(manifest.options, "options.html");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_errors_are_specific() {
        let dir = temp_dir("errors");
        assert_eq!(read_manifest(&dir), Err(ManifestError::Missing));
        fs::write(dir.join("manifest.json"), "not json").unwrap();
        assert_eq!(read_manifest(&dir), Err(ManifestError::InvalidJson));
        fs::write(dir.join("manifest.json"), r#"{"manifest_version":4,"name":"X"}"#).unwrap();
        assert_eq!(read_manifest(&dir), Err(ManifestError::UnsupportedVersion));
        fs::write(dir.join("manifest.json"), r#"{"manifest_version":3,"version":"1"}"#).unwrap();
        assert_eq!(read_manifest(&dir), Err(ManifestError::MissingName));
        fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"X","action":{"default_popup":"../secret.html"}}"#,
        )
        .unwrap();
        assert_eq!(read_manifest(&dir), Err(ManifestError::UnsafePath));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn localized_names_fall_back_to_the_folder_name() {
        let dir = temp_dir("localized");
        let ext = dir.join("My Extension");
        fs::create_dir_all(&ext).unwrap();
        fs::write(ext.join("manifest.json"), r#"{"manifest_version":3,"name":"__MSG_appName__"}"#).unwrap();
        assert_eq!(read_manifest(&ext).unwrap().name, "My Extension");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn page_paths_cannot_escape_the_extension_folder() {
        assert_eq!(sanitize_page("./popup.html"), Some("popup.html".into()));
        assert_eq!(sanitize_page("ui\\panel.html"), Some("ui/panel.html".into()));
        for bad in [
            "",
            "/popup.html",
            "//evil.example/popup.html",
            "../popup.html",
            "ui/../../popup.html",
            "https://evil.example/popup.html",
            "C:/Windows/win.ini",
            "popup.html?x=1",
            "popup.html#hash",
            "popup\0.html",
        ] {
            assert_eq!(sanitize_page(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn page_urls_need_a_real_extension_id_and_relative_page() {
        let id = "a".repeat(32);
        assert_eq!(page_url(&id, "popup.html"), Some(format!("chrome-extension://{id}/popup.html")));
        assert_eq!(page_url("not-an-id", "popup.html"), None);
        assert_eq!(page_url(&"z".repeat(32), "popup.html"), None);
        assert_eq!(page_url(&id, "../evil.html"), None);
    }

    #[test]
    fn store_sanitizes_dedupes_and_round_trips() {
        let dir = temp_dir("store");
        let path = dir.join("extensions.json");
        let id = "b".repeat(32);
        let good = ExtensionMeta {
            id: id.clone(),
            name: "Good".into(),
            folder: "C:/ext/good".into(),
            popup: "./popup.html".into(),
            options: "../options.html".into(),
        };
        let store = ExtensionStore {
            extensions: vec![
                good.clone(),
                good.clone(),
                ExtensionMeta { id: "bad".into(), ..good.clone() },
            ],
        }
        .sanitized();
        assert_eq!(store.extensions.len(), 1);
        assert_eq!(store.extensions[0].popup, "popup.html");
        assert_eq!(store.extensions[0].options, "");
        store.save(&path).unwrap();
        assert_eq!(ExtensionStore::load(&path), store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pruning_keeps_extensions_whose_folder_is_still_there() {
        let dir = temp_dir("prune");
        let present = dir.join("present");
        let gone = dir.join("gone");
        fs::create_dir_all(&present).unwrap();
        fs::write(present.join("manifest.json"), r#"{"manifest_version":3,"name":"Present"}"#).unwrap();
        let mut store = ExtensionStore {
            extensions: vec![
                ExtensionMeta {
                    id: "a".repeat(32),
                    name: "Present".into(),
                    folder: present.to_string_lossy().into_owned(),
                    popup: String::new(),
                    options: String::new(),
                },
                ExtensionMeta {
                    id: "b".repeat(32),
                    name: "Gone".into(),
                    folder: gone.to_string_lossy().into_owned(),
                    popup: String::new(),
                    options: String::new(),
                },
            ],
        };
        assert!(store.retain_existing_folders());
        assert_eq!(store.extensions.len(), 1);
        assert_eq!(store.extensions[0].name, "Present");
        assert!(!store.retain_existing_folders());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitized_keeps_at_most_the_extension_limit() {
        let mut extensions = Vec::new();
        for index in 0..(MAX_EXTENSIONS + 5) {
            let id: String = format!("{index:032x}").chars().map(|c| char::from(b'a' + c.to_digit(16).unwrap() as u8)).collect();
            extensions.push(ExtensionMeta {
                id,
                name: format!("Extension {index}"),
                folder: format!("C:/ext/{index}"),
                popup: String::new(),
                options: String::new(),
            });
        }
        let store = ExtensionStore { extensions }.sanitized();
        assert_eq!(store.extensions.len(), MAX_EXTENSIONS);
    }
}
