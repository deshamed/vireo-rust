//! Browser extensions: manifest validation, safe page URLs, and the small
//! metadata file that remembers where each unpacked extension lives (its
//! popup/options pages and folder). The engine (WebView2 on Windows) keeps the
//! loaded extension itself; this file only adds what its API does not tell us.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const EXTENSIONS_FILE: &str = "extensions.json";
/// WebView2 introduced `ICoreWebView2Profile7` (browser extensions) in this runtime.
pub const MIN_WEBVIEW2: &str = "120.0.2210.55";
pub const MAX_EXTENSIONS: usize = 64;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_ICON_BYTES: u64 = 32 * 1024;
const MAX_ICON_URL: usize = 48 * 1024;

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
    /// Shown as a button in the toolbar.
    #[serde(default)]
    pub pinned: bool,
    /// Small data URL of the extension icon, empty when it has none.
    #[serde(default)]
    pub icon: String,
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
            meta.icon = sanitize_icon(&meta.icon);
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

    /// Add or replace the entry for `meta`'s id. A reload keeps the pin state
    /// and the old icon when the manifest no longer supplies one.
    pub fn upsert(&mut self, mut meta: ExtensionMeta) {
        if let Some(old) = self.extensions.iter().find(|old| old.id.eq_ignore_ascii_case(&meta.id)) {
            meta.pinned = old.pinned;
            if meta.icon.is_empty() {
                meta.icon = old.icon.clone();
            }
        }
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
    /// Data URL of the toolbar icon, empty when none can be read.
    pub icon: String,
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
    manifest_from_json(&json, folder.file_name().and_then(|n| n.to_str()).unwrap_or("Extension"), folder)
}

fn manifest_from_json(json: &Value, folder_name: &str, folder: &Path) -> Result<Manifest, ManifestError> {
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
    let icon = manifest_icon(json, folder);
    Ok(Manifest { name, popup, options, icon })
}

/// Icon files in order of preference: the action icon first, then `icons`.
fn icon_candidates(json: &Value) -> Vec<String> {
    let mut candidates = Vec::new();
    for path in [
        &["action", "default_icon"][..],
        &["browser_action", "default_icon"][..],
        &["page_action", "default_icon"][..],
        &["icons"][..],
    ] {
        let mut value = json;
        let mut missing = false;
        for part in path {
            match value.get(*part) {
                Some(next) => value = next,
                None => {
                    missing = true;
                    break;
                }
            }
        }
        if missing || value.is_null() {
            continue;
        }
        collect_icon_paths(value, &mut candidates);
    }
    candidates
}

fn collect_icon_paths(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(raw) => {
            if let Some(path) = sanitize_page(raw) {
                out.push(path);
            }
        }
        Value::Object(map) => {
            let mut entries: Vec<(u32, String)> = map
                .iter()
                .filter_map(|(key, val)| Some((key.trim().parse::<u32>().unwrap_or(0), val.as_str()?.to_string())))
                .collect();
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.0));
            for (_, raw) in entries {
                if let Some(path) = sanitize_page(&raw) {
                    out.push(path);
                }
            }
        }
        _ => {}
    }
}

fn manifest_icon(json: &Value, folder: &Path) -> String {
    for path in icon_candidates(json) {
        let file = folder.join(&path);
        let Ok(meta) = fs::metadata(&file) else { continue };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_ICON_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&file) else { continue };
        let Some(mime) = image_mime(&bytes) else { continue };
        if bytes.len() > MAX_ICON_BYTES as usize {
            continue;
        }
        return format!("data:{mime};base64,{}", BASE64.encode(&bytes));
    }
    String::new()
}

fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 4 && bytes[..4] == [0, 0, 1, 0] {
        Some("image/x-icon")
    } else {
        None
    }
}

/// Keep only small raster data URLs of the allowed types.
fn sanitize_icon(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > MAX_ICON_URL {
        return String::new();
    }
    let Some((meta, data)) = raw.split_once(',') else { return String::new() };
    let allowed = matches!(
        meta,
        "data:image/png;base64"
            | "data:image/jpeg;base64"
            | "data:image/webp;base64"
            | "data:image/gif;base64"
            | "data:image/x-icon;base64"
    );
    if !allowed || data.is_empty() || !data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')) {
        return String::new();
    }
    raw.to_string()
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

/// Chrome Web Store download links that the page offers through the engine.
const CWS_PLACEHOLDER_HOST: &str = "permanently-removed.invalid";
const CWS_UPDATE_HOST: &str = "clients2.google.com";
const CWS_UPDATE_PATH: &str = "/service/update2/crx";
pub const MAX_CRX_BYTES: usize = 160 * 1024 * 1024;
const MAX_UNPACKED_BYTES: usize = 256 * 1024 * 1024;
const MAX_UNPACKED_FILES: usize = 20_000;

/// The extension id in a Chrome Web Store CRX address (`x=id%3D<id>...`).
pub fn cws_id_from_crx_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let known = host == CWS_PLACEHOLDER_HOST || (host == CWS_UPDATE_HOST && parsed.path() == CWS_UPDATE_PATH);
    if !known {
        return None;
    }
    let x = parsed.query_pairs().find(|(key, _)| key == "x")?.1.into_owned();
    let id = x.split('&').find_map(|part| part.strip_prefix("id="))?.to_ascii_lowercase();
    id_valid(&id).then_some(id)
}

/// Rewrite the placeholder CRX address that a Chrome Web Store page gives to
/// the engine into the update service address that serves the same file.
pub fn cws_crx_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    if parsed.scheme() != "https" || parsed.host_str()?.to_ascii_lowercase() != CWS_PLACEHOLDER_HOST {
        return None;
    }
    if !matches!(parsed.path(), "" | "/") {
        return None;
    }
    cws_id_from_crx_url(raw)?;
    let query = parsed.query()?;
    Some(format!("https://{CWS_UPDATE_HOST}{CWS_UPDATE_PATH}?{query}"))
}

/// Only a Chrome Web Store page (or a download retried with no page of origin)
/// may hand Vireo a CRX file that it installs without asking.
pub fn cws_referer_allowed(referer: Option<&str>) -> bool {
    let Some(raw) = referer.map(str::trim).filter(|r| !r.is_empty()) else {
        return true;
    };
    let Ok(parsed) = url::Url::parse(raw) else { return false };
    if parsed.scheme() != "https" {
        return false;
    }
    matches!(
        parsed.host_str().map(str::to_ascii_lowercase).as_deref(),
        Some("chromewebstore.google.com" | "chrome.google.com" | "clients2.google.com")
    )
}

/// Whether a finished download is a Chrome Web Store extension that may be installed.
pub fn cws_install_source(url: &str, referer: Option<&str>) -> bool {
    cws_id_from_crx_url(url).is_some() && cws_referer_allowed(referer)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrxError {
    NotCrx,
    BadArchive,
    UnsafeEntry,
    TooLarge,
}

impl CrxError {
    pub fn key(self) -> &'static str {
        "settings.extensions.errBadCrx"
    }
}

/// Unpack a CRX2/CRX3 file into `dest` (which should be a new, empty folder).
/// Only normal files and folders with safe relative names are accepted. Callers
/// must fetch the file over HTTPS from the Chrome Web Store update service.
pub fn unpack_crx(crx: &[u8], dest: &Path) -> Result<(), CrxError> {
    let zip = crx_zip(crx)?;
    extract_zip(zip, dest)
}

fn crx_zip(crx: &[u8]) -> Result<&[u8], CrxError> {
    if crx.len() < 12 || &crx[..4] != b"Cr24" {
        return Err(CrxError::NotCrx);
    }
    let version = u32::from_le_bytes([crx[4], crx[5], crx[6], crx[7]]);
    let start = match version {
        3 => 12usize.checked_add(u32::from_le_bytes([crx[8], crx[9], crx[10], crx[11]]) as usize),
        2 => {
            if crx.len() < 16 {
                return Err(CrxError::NotCrx);
            }
            let key = u32::from_le_bytes([crx[8], crx[9], crx[10], crx[11]]) as usize;
            let sig = u32::from_le_bytes([crx[12], crx[13], crx[14], crx[15]]) as usize;
            16usize.checked_add(key).and_then(|n| n.checked_add(sig))
        }
        _ => None,
    }
    .ok_or(CrxError::NotCrx)?;
    if start < 12 || start >= crx.len() {
        return Err(CrxError::NotCrx);
    }
    Ok(&crx[start..])
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    let slice = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn windows_reserved(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment).trim_end_matches([' ', '.']).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")), Some(n) if n.len() == 1 && (b'1'..=b'9').contains(&n.as_bytes()[0]))
}

fn safe_zip_name(raw: &[u8]) -> Result<(String, bool), CrxError> {
    let name = std::str::from_utf8(raw).map_err(|_| CrxError::UnsafeEntry)?;
    if name.is_empty() || name.len() > 1024 || name.starts_with('/') || name.contains('\\') {
        return Err(CrxError::UnsafeEntry);
    }
    let is_dir = name.ends_with('/');
    let body = name.trim_end_matches('/');
    if body.is_empty() {
        return Err(CrxError::UnsafeEntry);
    }
    let mut parts = Vec::new();
    for segment in body.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(CrxError::UnsafeEntry);
        }
        if segment.contains(':') || segment.ends_with('.') || segment.ends_with(' ') || segment.chars().any(|c| c.is_control()) {
            return Err(CrxError::UnsafeEntry);
        }
        if windows_reserved(segment) {
            return Err(CrxError::UnsafeEntry);
        }
        parts.push(segment);
    }
    Ok((parts.join("/"), is_dir))
}

fn extract_zip(zip: &[u8], dest: &Path) -> Result<(), CrxError> {
    if zip.len() < 22 {
        return Err(CrxError::BadArchive);
    }
    // The end-of-central-directory record sits in the last 65,557 bytes.
    let mut eocd = None;
    let first = zip.len().saturating_sub(22 + 65_535);
    for at in (first..=zip.len() - 22).rev() {
        if zip.get(at..at + 4) == Some(b"PK\x05\x06") {
            let comment = le16(zip, at + 20).unwrap_or(u16::MAX) as usize;
            if at + 22 + comment == zip.len() {
                eocd = Some(at);
                break;
            }
        }
    }
    let eocd = eocd.ok_or(CrxError::BadArchive)?;
    let disk = le16(zip, eocd + 4).ok_or(CrxError::BadArchive)?;
    let cd_disk = le16(zip, eocd + 6).ok_or(CrxError::BadArchive)?;
    let entries_disk = le16(zip, eocd + 8).ok_or(CrxError::BadArchive)?;
    let entries = le16(zip, eocd + 10).ok_or(CrxError::BadArchive)?;
    let cd_size = le32(zip, eocd + 12).ok_or(CrxError::BadArchive)?;
    let cd_offset = le32(zip, eocd + 16).ok_or(CrxError::BadArchive)?;
    if disk != 0 || cd_disk != 0 || entries_disk != entries {
        return Err(CrxError::BadArchive);
    }
    if entries == u16::MAX || cd_size == u32::MAX || cd_offset == u32::MAX {
        return Err(CrxError::BadArchive);
    }
    if entries as usize > MAX_UNPACKED_FILES {
        return Err(CrxError::TooLarge);
    }
    let cd_start = cd_offset as usize;
    let cd_end = cd_start.checked_add(cd_size as usize).ok_or(CrxError::BadArchive)?;
    if cd_end > eocd {
        return Err(CrxError::BadArchive);
    }

    std::fs::create_dir_all(dest).map_err(|_| CrxError::BadArchive)?;
    let mut pos = cd_start;
    let mut unpacked_total = 0usize;
    for _ in 0..entries {
        if pos.checked_add(46).is_none_or(|end| end > cd_end) || zip.get(pos..pos + 4) != Some(b"PK\x01\x02") {
            return Err(CrxError::BadArchive);
        }
        let flags = le16(zip, pos + 8).ok_or(CrxError::BadArchive)?;
        let method = le16(zip, pos + 10).ok_or(CrxError::BadArchive)?;
        let compressed = le32(zip, pos + 20).ok_or(CrxError::BadArchive)? as usize;
        let unpacked = le32(zip, pos + 24).ok_or(CrxError::BadArchive)? as usize;
        let name_len = le16(zip, pos + 28).ok_or(CrxError::BadArchive)? as usize;
        let extra_len = le16(zip, pos + 30).ok_or(CrxError::BadArchive)? as usize;
        let comment_len = le16(zip, pos + 32).ok_or(CrxError::BadArchive)? as usize;
        let attrs = le32(zip, pos + 38).ok_or(CrxError::BadArchive)?;
        let local_offset = le32(zip, pos + 42).ok_or(CrxError::BadArchive)? as usize;
        let next = pos.checked_add(46 + name_len + extra_len + comment_len).ok_or(CrxError::BadArchive)?;
        if next > cd_end {
            return Err(CrxError::BadArchive);
        }
        let name_raw = &zip[pos + 46..pos + 46 + name_len];
        pos = next;

        if flags & 0x0041 != 0 {
            return Err(CrxError::BadArchive);
        }
        if compressed == u32::MAX as usize || unpacked == u32::MAX as usize || local_offset == u32::MAX as usize {
            return Err(CrxError::BadArchive);
        }
        if method != 0 && method != 8 {
            return Err(CrxError::BadArchive);
        }
        let kind = (attrs >> 16) & 0o170000;
        if !matches!(kind, 0 | 0o100000 | 0o040000) {
            return Err(CrxError::UnsafeEntry);
        }
        let (name, mut is_dir) = safe_zip_name(name_raw)?;
        if kind == 0o040000 {
            is_dir = true;
        }
        let local = local_offset;
        if local.checked_add(30).is_none_or(|end| end > zip.len()) || zip.get(local..local + 4) != Some(b"PK\x03\x04") {
            return Err(CrxError::BadArchive);
        }
        let local_name = le16(zip, local + 26).ok_or(CrxError::BadArchive)? as usize;
        let local_extra = le16(zip, local + 28).ok_or(CrxError::BadArchive)? as usize;
        let data_start = local.checked_add(30 + local_name + local_extra).ok_or(CrxError::BadArchive)?;
        let data_end = data_start.checked_add(compressed).ok_or(CrxError::BadArchive)?;
        if data_end > zip.len() {
            return Err(CrxError::BadArchive);
        }
        let raw = &zip[data_start..data_end];
        let out = dest.join(&name);
        if is_dir {
            std::fs::create_dir_all(&out).map_err(|_| CrxError::BadArchive)?;
            continue;
        }
        unpacked_total = unpacked_total.checked_add(unpacked).ok_or(CrxError::TooLarge)?;
        if unpacked_total > MAX_UNPACKED_BYTES {
            return Err(CrxError::TooLarge);
        }
        let data = match method {
            0 => {
                if compressed != unpacked {
                    return Err(CrxError::BadArchive);
                }
                raw.to_vec()
            }
            _ => {
                let limit = unpacked.checked_add(1).ok_or(CrxError::TooLarge)?;
                let decoded = miniz_oxide::inflate::decompress_to_vec_with_limit(raw, limit).map_err(|_| CrxError::BadArchive)?;
                if decoded.len() != unpacked {
                    return Err(CrxError::BadArchive);
                }
                decoded
            }
        };
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|_| CrxError::BadArchive)?;
        }
        std::fs::write(&out, &data).map_err(|_| CrxError::BadArchive)?;
    }
    if pos != cd_end {
        return Err(CrxError::BadArchive);
    }
    Ok(())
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
    fn manifest_icon_becomes_a_small_safe_data_url() {
        let dir = temp_dir("icon");
        let png = b"\x89PNG\r\n\x1a\n1234";
        fs::write(dir.join("icon.png"), png).unwrap();
        fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Icon Test","action":{"default_icon":{"16":"icon.png"}}}"#,
        )
        .unwrap();
        let manifest = read_manifest(&dir).unwrap();
        assert_eq!(manifest.icon, format!("data:image/png;base64,{}", BASE64.encode(png)));

        // An icon path that leaves the folder is ignored, not read.
        let secret = dir.parent().unwrap().join("vireo-ext-secret.png");
        fs::write(&secret, png).unwrap();
        fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Bad Icon","icons":{"48":"../vireo-ext-secret.png"}}"#,
        )
        .unwrap();
        assert!(read_manifest(&dir).unwrap().icon.is_empty());
        let _ = fs::remove_file(&secret);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitized_icons_reject_other_data_and_keep_pin_state_on_upsert() {
        let id = "c".repeat(32);
        let good = ExtensionMeta {
            id: id.clone(),
            name: "Old".into(),
            folder: "C:/ext/icon".into(),
            popup: String::new(),
            options: String::new(),
            pinned: true,
            icon: "data:image/png;base64,iVBORw0KGgo=".into(),
        };
        let bad = ExtensionMeta { icon: "javascript:alert(1)".into(), ..good.clone() };
        let store = ExtensionStore { extensions: vec![bad] }.sanitized();
        assert!(store.extensions[0].icon.is_empty());
        assert!(store.extensions[0].pinned);

        let mut store = ExtensionStore::default();
        store.upsert(good.clone());
        store.upsert(ExtensionMeta { name: "New".into(), icon: String::new(), ..good });
        assert_eq!(store.extensions.len(), 1);
        assert_eq!(store.extensions[0].name, "New");
        assert!(store.extensions[0].pinned, "a reload keeps the pin");
        assert!(!store.extensions[0].icon.is_empty(), "a reload keeps the old icon");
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
            pinned: true,
            icon: "data:image/png;base64,iVBORw0KGgo=".into(),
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
        assert!(store.extensions[0].pinned, "pin state survives a round trip");
        assert_eq!(store.extensions[0].icon, "data:image/png;base64,iVBORw0KGgo=");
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
                    pinned: false,
                    icon: String::new(),
                },
                ExtensionMeta {
                    id: "b".repeat(32),
                    name: "Gone".into(),
                    folder: gone.to_string_lossy().into_owned(),
                    popup: String::new(),
                    options: String::new(),
                    pinned: false,
                    icon: String::new(),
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
                pinned: false,
                icon: String::new(),
            });
        }
        let store = ExtensionStore { extensions }.sanitized();
        assert_eq!(store.extensions.len(), MAX_EXTENSIONS);
    }

    fn test_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut zip = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in entries {
            let (method, body): (u16, Vec<u8>) = if *deflate {
                (8, miniz_oxide::deflate::compress_to_vec(data, 6))
            } else {
                (0, data.to_vec())
            };
            let offset = zip.len() as u32;
            let name = name.as_bytes();
            zip.extend_from_slice(b"PK\x03\x04");
            zip.extend_from_slice(&20u16.to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(&method.to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(&0u32.to_le_bytes());
            zip.extend_from_slice(&(body.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(name);
            zip.extend_from_slice(&body);

            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name);
        }
        let cd_offset = zip.len() as u32;
        let count = entries.len() as u16;
        zip.extend_from_slice(&central);
        zip.extend_from_slice(b"PK\x05\x06");
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&count.to_le_bytes());
        zip.extend_from_slice(&count.to_le_bytes());
        zip.extend_from_slice(&(central.len() as u32).to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip
    }

    fn test_crx(zip: &[u8]) -> Vec<u8> {
        let mut crx = b"Cr24".to_vec();
        crx.extend_from_slice(&3u32.to_le_bytes());
        crx.extend_from_slice(&4u32.to_le_bytes());
        crx.extend_from_slice(&[0, 0, 0, 0]);
        crx.extend_from_slice(zip);
        crx
    }

    #[test]
    fn chrome_web_store_crx_addresses_are_rewritten_and_checked() {
        let placeholder = "https://permanently-removed.invalid/?response=redirect&os=win&arch=x64&prod=chromiumcrx&prodchannel=&prodversion=159.0.4402.78&lang=en-US&acceptformat=crx3,puff&x=id%3Dlmjnegcaeklhafolokijcfjliaokphfk%26installsource%3Dondemand%26uc";
        let fixed = cws_crx_url(placeholder).expect("the placeholder is rewritten");
        assert!(fixed.starts_with("https://clients2.google.com/service/update2/crx?response=redirect&"));
        assert_eq!(cws_id_from_crx_url(placeholder).as_deref(), Some("lmjnegcaeklhafolokijcfjliaokphfk"));
        assert_eq!(cws_id_from_crx_url(&fixed).as_deref(), Some("lmjnegcaeklhafolokijcfjliaokphfk"));
        assert_eq!(cws_crx_url(&fixed), None, "the real address is already used as it is");
        assert!(cws_install_source(&fixed, None), "a retried download has no page of origin");
        assert!(cws_install_source(&fixed, Some("https://chromewebstore.google.com/detail/x/lmjnegcaeklhafolokijcfjliaokphfk")));
        assert!(cws_install_source(&fixed, Some("https://chrome.google.com/webstore/detail/x")));
        assert!(!cws_install_source(&fixed, Some("https://evil.example/")));
        assert!(!cws_install_source(&fixed, Some("http://chromewebstore.google.com/detail/x")));
        assert!(!cws_install_source("https://evil.example/file.crx", None));
        for bad in [
            "http://permanently-removed.invalid/?x=id%3Dlmjnegcaeklhafolokijcfjliaokphfk",
            "https://evil.example/?x=id%3Dlmjnegcaeklhafolokijcfjliaokphfk",
            "https://permanently-removed.invalid/?x=id%3Dnot%2Dan%2Did",
            "https://clients2.google.com/other?x=id%3Dlmjnegcaeklhafolokijcfjliaokphfk",
            "https://permanently-removed.invalid/",
        ] {
            assert_eq!(cws_crx_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn crx_archives_unpack_into_the_extension_folder() {
        let dir = temp_dir("crx");
        let zip = test_zip(&[
            ("manifest.json", br#"{"manifest_version":3,"name":"Packed","version":"1","action":{"default_popup":"popup.html"}}"#, true),
            ("popup.html", b"<h1>ok</h1>", false),
            ("icons/", b"", false),
        ]);
        let out = dir.join("packed");
        unpack_crx(&test_crx(&zip), &out).unwrap();
        assert_eq!(read_manifest(&out).unwrap().name, "Packed");
        assert_eq!(fs::read(out.join("popup.html")).unwrap(), b"<h1>ok</h1>");
        assert!(out.join("icons").is_dir());

        let bad = dir.join("bad");
        let travel = test_zip(&[("../escape.txt", b"x", false)]);
        assert_eq!(unpack_crx(&test_crx(&travel), &bad), Err(CrxError::UnsafeEntry));
        assert!(!dir.join("escape.txt").exists());
        for name in ["/abs.txt", "a\\b.txt", "C:/x.txt", "CON", "dir/..", "trail."] {
            let zip = test_zip(&[(name, b"x", false)]);
            assert_eq!(unpack_crx(&test_crx(&zip), &bad.join("each")), Err(CrxError::UnsafeEntry), "{name}");
        }
        assert_eq!(unpack_crx(b"not a crx", &bad), Err(CrxError::NotCrx));
        assert_eq!(unpack_crx(&test_crx(b"not a zip"), &bad), Err(CrxError::BadArchive));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crx_archives_refuse_encrypted_symlink_and_oversized_entries() {
        let dir = temp_dir("crx-bad-meta");
        let base = test_zip(&[("file.txt", b"x", false)]);
        let eocd = base.len() - 22;
        let central = u32::from_le_bytes([base[eocd + 16], base[eocd + 17], base[eocd + 18], base[eocd + 19]]) as usize;

        let mut encrypted = base.clone();
        encrypted[central + 8] = 1;
        assert_eq!(unpack_crx(&test_crx(&encrypted), &dir.join("one")), Err(CrxError::BadArchive));

        let mut symlink = base.clone();
        symlink[central + 38..central + 42].copy_from_slice(&(0o120777u32 << 16).to_le_bytes());
        assert_eq!(unpack_crx(&test_crx(&symlink), &dir.join("two")), Err(CrxError::UnsafeEntry));

        let mut zip64 = base.clone();
        zip64[central + 24..central + 28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(unpack_crx(&test_crx(&zip64), &dir.join("three")), Err(CrxError::BadArchive));

        let mut huge = base.clone();
        huge[central + 10..central + 12].copy_from_slice(&8u16.to_le_bytes());
        huge[central + 24..central + 28].copy_from_slice(&((MAX_UNPACKED_BYTES + 1) as u32).to_le_bytes());
        assert_eq!(unpack_crx(&test_crx(&huge), &dir.join("four")), Err(CrxError::TooLarge));
        let _ = fs::remove_dir_all(&dir);
    }
}
