//! Browser extensions in the Settings page: list, add, enable, remove, reload,
//! and open popup/options pages. The engine callbacks come back as
//! [`UserEvent::Extensions`].
//!
//! Extension metadata lives in one file of the normal profile
//! (`config/extensions.json`), shared by every window. Each operation reads
//! that file fresh and saves it again, so a second window cannot hide or
//! overwrite what another window added.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Browser, News, UserEvent};
use crate::extensions::{self, ExtensionMeta, ExtensionStore, Manifest};
use crate::i18n;
use crate::ipc::{Capability, ExtensionPage};
use crate::platform::{self, EngineExtension};
use crate::protocol::InternalPage;
use crate::tabs::{Placement, TabId};

type Reply = (TabId, Capability);

/// The engine's answer to one extension action.
#[derive(Debug, Clone)]
pub enum ExtensionEvent {
    Listed {
        reply: Reply,
        result: Result<Vec<EngineExtension>, String>,
    },
    Added {
        reply: Reply,
        folder: PathBuf,
        manifest: Manifest,
        result: Result<EngineExtension, String>,
    },
    Enabled {
        reply: Reply,
        id: String,
        enabled: bool,
        result: Result<(), String>,
    },
    Removed {
        reply: Reply,
        id: String,
        result: Result<(), String>,
    },
    Reloaded {
        reply: Reply,
        previous_id: String,
        folder: PathBuf,
        manifest: Manifest,
        result: Result<EngineExtension, String>,
    },
    /// The engine answered the startup query for the toolbar buttons.
    Synced {
        result: Result<Vec<EngineExtension>, String>,
    },
    /// A Chrome Web Store CRX download was unpacked on a worker thread.
    Unpacked {
        id: String,
        result: Result<(PathBuf, Manifest), String>,
    },
    /// A Chrome Web Store CRX download was unpacked and handed to the engine.
    Installed {
        folder: PathBuf,
        backup: Option<PathBuf>,
        manifest: Manifest,
        previous_id: Option<String>,
        retry_add: bool,
        result: Result<EngineExtension, String>,
    },
}

fn display_name(ext: &EngineExtension, fallback: &str) -> String {
    let engine_name = ext.name.trim();
    if !engine_name.is_empty() && !engine_name.starts_with("__MSG_") {
        engine_name.chars().take(80).collect()
    } else if !fallback.trim().is_empty() {
        fallback.trim().chars().take(80).collect()
    } else {
        ext.id.clone()
    }
}

impl Browser {
    fn ext_text(&self, key: &str) -> String {
        i18n::t(&self.config.language, key)
    }

    fn ext_failure(&self, detail: &str) -> String {
        let prefix = self.ext_text("settings.extensions.actionFailed");
        if detail.trim().is_empty() { prefix } else { format!("{prefix} {detail}") }
    }

    /// The profile's extension metadata. Reading it fresh for each operation
    /// keeps every window in step with the others and with the engine.
    fn extension_store(&self) -> ExtensionStore {
        if self.is_private() { ExtensionStore::default() } else { ExtensionStore::load(&self.paths.extensions_file()) }
    }

    fn send_extensions(&self, tab: TabId, cap: Capability, items: &[EngineExtension]) {
        if cap != Capability::Settings || !matches!(self.views.kind(tab), Some(crate::webview::ViewKind::Internal)) {
            return;
        }
        let store = self.extension_store();
        let mut list: Vec<Value> = Vec::new();
        if !self.is_private() {
            // The engine also lists its built-in component extensions (PDF viewer,
            // clipboard). Show only the unpacked extensions that the person added.
            for ext in items {
                let Some(meta) = store.get(&ext.id) else { continue };
                list.push(json!({
                    "id": ext.id,
                    "name": display_name(ext, &meta.name),
                    "enabled": ext.enabled,
                    "popup": meta.popup.clone(),
                    "options": meta.options.clone(),
                    "folder": meta.folder.clone(),
                    "pinned": meta.pinned,
                }));
            }
            list.sort_by(|a, b| {
                let left = a["name"].as_str().unwrap_or_default().to_lowercase();
                let right = b["name"].as_str().unwrap_or_default().to_lowercase();
                left.cmp(&right)
            });
        }
        self.send_to_page(
            tab,
            cap,
            &json!({
                "type": "extensions",
                "supported": platform::extensions_supported(),
                "private": self.is_private(),
                "minVersion": extensions::MIN_WEBVIEW2,
                "items": list,
            }),
        );
    }

    fn send_extension_error(&self, tab: TabId, cap: Capability, message: &str) {
        self.send_to_page(tab, cap, &json!({ "type": "extensionError", "message": message }));
    }

    fn send_extension_toast(&self, tab: TabId, cap: Capability, message: &str) {
        self.send_to_page(tab, cap, &json!({ "type": "extensionToast", "message": message }));
    }

    /// Save extension metadata before any engine reply or Settings refresh can
    /// read it again. The file is small and changes only after a person acts.
    fn save_extensions(&mut self, store: &ExtensionStore) {
        if !self.is_private() && self.storage_policy.allows_config_write()
            && let Err(error) = store.save(&self.paths.extensions_file())
        {
            tracing::error!("could not save browser extensions: {error}");
        }
        self.update_pinned_extensions(store);
    }

    fn tell_extension_windows(&self) {
        self.tell_windows(News::Extensions {
            pinned: self.pinned_extensions.clone(),
            enabled: self.extension_enabled.clone(),
        });
    }

    /// Load the pinned buttons of the toolbar and ask the engine which of them
    /// are enabled. The list arrives as [`ExtensionEvent::Synced`].
    pub(super) fn sync_pinned_extensions(&mut self) {
        if self.is_private() {
            return;
        }
        let store = self.extension_store();
        self.update_pinned_extensions(&store);
        if self.pinned_extensions.is_empty() || !platform::extensions_supported() {
            return;
        }
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        self.views.engine().extensions_list(move |result| {
            let _ = proxy.send_event(UserEvent::Extensions {
                window,
                event: ExtensionEvent::Synced { result },
            });
        });
    }

    fn update_pinned_extensions(&mut self, store: &ExtensionStore) {
        let next: Vec<ExtensionMeta> = store.extensions.iter().filter(|meta| meta.pinned).cloned().collect();
        if next != self.pinned_extensions {
            self.pinned_extensions = next;
            self.chrome_dirty = true;
        }
    }

    fn update_extension_enabled(&mut self, items: &[EngineExtension]) {
        let next: HashMap<String, bool> =
            items.iter().map(|ext| (ext.id.to_ascii_lowercase(), ext.enabled)).collect();
        if next != self.extension_enabled {
            self.extension_enabled = next;
            self.chrome_dirty = true;
        }
    }

    /// Close tabs that show a page of this extension. Disabling, removing or
    /// reloading an extension unloads it in the engine, so its open pages can
    /// no longer load.
    fn close_extension_tabs(&mut self, id: &str) {
        let prefix = format!("chrome-extension://{}/", id.to_ascii_lowercase());
        let tabs: Vec<TabId> = self
            .tabs
            .tabs()
            .iter()
            .filter(|t| t.url.to_ascii_lowercase().starts_with(&prefix))
            .map(|t| t.id)
            .collect();
        for tab in tabs {
            self.close_tab(tab);
        }
    }

    fn toast_extension_views(&self, message: &str) {
        for tab in self.tabs_showing(InternalPage::Settings) {
            self.send_extension_toast(tab, Capability::Settings, message);
        }
    }

    fn error_extension_views(&self, message: &str) {
        for tab in self.tabs_showing(InternalPage::Settings) {
            self.send_extension_error(tab, Capability::Settings, message);
        }
    }

    pub(super) fn refresh_all_extension_views(&mut self) {
        for tab in self.tabs_showing(InternalPage::Settings) {
            self.refresh_extensions(tab, Capability::Settings);
        }
    }

    fn show_chrome_toast(&self, message: &str) {
        if let Ok(text) = serde_json::to_string(message) {
            self.views.eval_chrome(&format!("window.mb && window.mb.showToast && window.mb.showToast({text});"));
        }
    }

    fn extension_install_failed(&self, message: &str) {
        tracing::warn!("a downloaded extension could not be installed: {message}");
        self.error_extension_views(message);
        self.show_chrome_toast(message);
    }

    /// A finished `.crx` download from the Chrome Web Store update service is
    /// unpacked on a worker thread, then moved into the profile and handed to the engine.
    pub(super) fn install_downloaded_crx(&mut self, path: &Path, url: &str) {
        if self.is_private() || !platform::extensions_supported() {
            return;
        }
        let Some(id) = extensions::cws_id_from_crx_url(url) else { return };
        if !path.is_file() {
            return;
        }
        let invalid = self.ext_text("settings.extensions.errBadCrx");
        let dir = self.paths.extensions_dir();
        if let Err(error) = std::fs::create_dir_all(&dir) {
            tracing::warn!("could not create the extensions folder: {error}");
            self.extension_install_failed(&invalid);
            return;
        }
        let staging = dir.join(format!(".{id}.installing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        let thread_staging = staging.clone();
        let path = path.to_path_buf();
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        let spawned = std::thread::Builder::new().name("vireo-crx-unpack".into()).spawn(move || {
            let result = (|| -> Result<(PathBuf, Manifest), &'static str> {
                let meta = std::fs::metadata(&path).map_err(|_| "settings.extensions.errBadCrx")?;
                if !meta.is_file() || meta.len() as usize > extensions::MAX_CRX_BYTES {
                    return Err("settings.extensions.errBadCrx");
                }
                let bytes = std::fs::read(&path).map_err(|_| "settings.extensions.errBadCrx")?;
                extensions::unpack_crx(&bytes, &thread_staging).map_err(|error| error.key())?;
                match extensions::read_manifest(&thread_staging) {
                    Ok(manifest) => Ok((thread_staging.clone(), manifest)),
                    Err(error) => {
                        let _ = std::fs::remove_dir_all(&thread_staging);
                        Err(error.key())
                    }
                }
            })();
            if result.is_err() {
                let _ = std::fs::remove_dir_all(&thread_staging);
            }
            let _ = proxy.send_event(UserEvent::Extensions {
                window,
                event: ExtensionEvent::Unpacked { id, result: result.map_err(str::to_string) },
            });
        });
        if let Err(error) = spawned {
            let _ = std::fs::remove_dir_all(&staging);
            tracing::warn!("could not start the extension unpacker: {error}");
            self.extension_install_failed(&invalid);
        }
    }

    fn finish_downloaded_crx(&mut self, id: String, staging: PathBuf, manifest: Manifest) {
        let invalid = self.ext_text("settings.extensions.errBadCrx");
        let dir = self.paths.extensions_dir();
        let folder = dir.join(&id);
        let pid = std::process::id();
        let backup = if folder.exists() {
            let backup = dir.join(format!(".{id}.old-{pid}"));
            let _ = std::fs::remove_dir_all(&backup);
            if let Err(error) = std::fs::rename(&folder, &backup) {
                let _ = std::fs::remove_dir_all(&staging);
                tracing::warn!("could not replace an old extension folder: {error}");
                self.extension_install_failed(&invalid);
                return;
            }
            Some(backup)
        } else {
            None
        };
        if let Err(error) = std::fs::rename(&staging, &folder) {
            if let Some(backup) = &backup {
                let _ = std::fs::rename(backup, &folder);
            }
            let _ = std::fs::remove_dir_all(&staging);
            tracing::warn!("could not move a new extension folder in place: {error}");
            self.extension_install_failed(&invalid);
            return;
        }
        let folder_key = extensions::folder_key(&folder.to_string_lossy());
        let existing_id = self
            .extension_store()
            .extensions
            .iter()
            .find(|meta| meta.id.eq_ignore_ascii_case(&id) || extensions::folder_key(&meta.folder) == folder_key)
            .map(|meta| meta.id.clone());
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        let event_folder = folder.clone();
        match existing_id {
            Some(previous_id) => {
                let reload_id = previous_id.clone();
                self.views.engine().extensions_reload(&reload_id, &folder, move |result| {
                    let _ = proxy.send_event(UserEvent::Extensions {
                        window,
                        event: ExtensionEvent::Installed {
                            folder: event_folder,
                            backup,
                            manifest,
                            previous_id: Some(previous_id),
                            retry_add: true,
                            result,
                        },
                    });
                });
            }
            None => {
                self.views.engine().extensions_add(&folder, move |result| {
                    let _ = proxy.send_event(UserEvent::Extensions {
                        window,
                        event: ExtensionEvent::Installed {
                            folder: event_folder,
                            backup,
                            manifest,
                            previous_id: None,
                            retry_add: false,
                            result,
                        },
                    });
                });
            }
        }
    }

    /// Ask the engine for its list and answer the Settings tab that asked.
    pub(super) fn refresh_extensions(&mut self, tab: TabId, cap: Capability) {
        if self.is_private() || !platform::extensions_supported() {
            self.send_extensions(tab, cap, &[]);
            return;
        }
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        self.views.engine().extensions_list(move |result| {
            let _ = proxy.send_event(UserEvent::Extensions {
                window,
                event: ExtensionEvent::Listed { reply: (tab, cap), result },
            });
        });
    }

    /// Every open Settings tab asks again after an extension changed.
    fn refresh_extension_views(&mut self, reply: Reply) {
        let mut asked = false;
        for tab in self.tabs_showing(InternalPage::Settings) {
            self.refresh_extensions(tab, Capability::Settings);
            asked |= tab == reply.0;
        }
        if !asked {
            self.refresh_extensions(reply.0, reply.1);
        }
    }

    pub(super) fn add_extension(&mut self, tab: TabId, cap: Capability) {
        if self.is_private() || !platform::extensions_supported() {
            self.send_extensions(tab, cap, &[]);
            return;
        }
        let Some(folder) = self.views.pick_folder(None) else {
            // The folder picker was closed without a choice: let Settings clear its busy state.
            self.send_to_page(tab, cap, &json!({ "type": "extensionIdle" }));
            return;
        };
        let manifest = match extensions::read_manifest(&folder) {
            Ok(manifest) => manifest,
            Err(error) => {
                let message = self.ext_text(error.key());
                self.send_extension_error(tab, cap, &message);
                return;
            }
        };
        let wanted_key = extensions::folder_key(&folder.to_string_lossy());
        if self.extension_store().extensions.iter().any(|meta| extensions::folder_key(&meta.folder) == wanted_key) {
            let message = self.ext_text("settings.extensions.errAlreadyAdded");
            self.send_extension_error(tab, cap, &message);
            return;
        }
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        let event_folder = folder.clone();
        self.views.engine().extensions_add(&folder, move |result| {
            let _ = proxy.send_event(UserEvent::Extensions {
                window,
                event: ExtensionEvent::Added { reply: (tab, cap), folder: event_folder, manifest, result },
            });
        });
    }

    pub(super) fn set_extension_enabled(&mut self, tab: TabId, cap: Capability, id: String, enabled: bool) {
        if self.is_private() || !platform::extensions_supported() {
            self.send_extensions(tab, cap, &[]);
            return;
        }
        if !extensions::id_valid(&id) {
            let message = self.ext_text("settings.extensions.errNotFound");
            self.send_extension_error(tab, cap, &message);
            return;
        }
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        let event_id = id.clone();
        self.views.engine().extensions_set_enabled(&id, enabled, move |result| {
            let _ = proxy.send_event(UserEvent::Extensions {
                window,
                event: ExtensionEvent::Enabled { reply: (tab, cap), id: event_id, enabled, result },
            });
        });
    }

    pub(super) fn set_extension_pinned(&mut self, tab: TabId, cap: Capability, id: String, pinned: bool) {
        if self.is_private() || !platform::extensions_supported() {
            self.send_extensions(tab, cap, &[]);
            return;
        }
        if !extensions::id_valid(&id) {
            let message = self.ext_text("settings.extensions.errNotFound");
            self.send_extension_error(tab, cap, &message);
            return;
        }
        let mut store = self.extension_store();
        let Some(meta) = store.extensions.iter_mut().find(|meta| meta.id.eq_ignore_ascii_case(&id)) else {
            let message = self.ext_text("settings.extensions.errNotFound");
            self.send_extension_error(tab, cap, &message);
            return;
        };
        meta.pinned = pinned;
        if pinned
            && let Ok(manifest) = extensions::read_manifest(Path::new(&meta.folder))
        {
            // Refresh the icon and pages for extensions that were added earlier.
            if !manifest.popup.is_empty() {
                meta.popup = manifest.popup;
            }
            if !manifest.options.is_empty() {
                meta.options = manifest.options;
            }
            if !manifest.icon.is_empty() {
                meta.icon = manifest.icon;
            }
        }
        self.save_extensions(&store);
        self.tell_extension_windows();
        let key = if pinned { "settings.extensions.pinned" } else { "settings.extensions.unpinned" };
        let message = self.ext_text(key);
        self.send_extension_toast(tab, cap, &message);
        self.refresh_extension_views((tab, cap));
    }

    pub(super) fn remove_extension(&mut self, tab: TabId, cap: Capability, id: String) {
        if self.is_private() || !platform::extensions_supported() {
            self.send_extensions(tab, cap, &[]);
            return;
        }
        if !extensions::id_valid(&id) {
            let message = self.ext_text("settings.extensions.errNotFound");
            self.send_extension_error(tab, cap, &message);
            return;
        }
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        let event_id = id.clone();
        self.views.engine().extensions_remove(&id, move |result| {
            let _ = proxy.send_event(UserEvent::Extensions {
                window,
                event: ExtensionEvent::Removed { reply: (tab, cap), id: event_id, result },
            });
        });
    }

    pub(super) fn reload_extension(&mut self, tab: TabId, cap: Capability, id: String) {
        if self.is_private() || !platform::extensions_supported() {
            self.send_extensions(tab, cap, &[]);
            return;
        }
        let Some(meta) = self.extension_store().get(&id).cloned() else {
            let message = self.ext_text("settings.extensions.errNotFound");
            self.send_extension_error(tab, cap, &message);
            return;
        };
        let folder = PathBuf::from(&meta.folder);
        let manifest = match extensions::read_manifest(&folder) {
            Ok(manifest) => manifest,
            Err(error) => {
                let message = self.ext_text(error.key());
                self.send_extension_error(tab, cap, &message);
                return;
            }
        };
        let proxy = self.proxy.clone();
        let window = self.views.window_id();
        let previous_id = id.clone();
        let event_folder = folder.clone();
        self.views.engine().extensions_reload(&id, &folder, move |result| {
            let _ = proxy.send_event(UserEvent::Extensions {
                window,
                event: ExtensionEvent::Reloaded { reply: (tab, cap), previous_id, folder: event_folder, manifest, result },
            });
        });
    }

    /// Open an extension page in a new tab. The URL comes only from stored,
    /// validated metadata; a page cannot name an arbitrary extension URL.
    pub(super) fn open_extension_page(&mut self, tab: TabId, cap: Capability, id: String, page: ExtensionPage) {
        if self.is_private() {
            return;
        }
        let Some(meta) = self.extension_store().get(&id).cloned() else {
            let message = self.ext_text("settings.extensions.errNotFound");
            self.send_extension_error(tab, cap, &message);
            return;
        };
        let (path, missing_key) = match page {
            ExtensionPage::Popup => (&meta.popup, "settings.extensions.noPopup"),
            ExtensionPage::Options => (&meta.options, "settings.extensions.noOptions"),
        };
        let Some(url) = extensions::page_url(&meta.id, path) else {
            let message = self.ext_text(missing_key);
            self.send_extension_error(tab, cap, &message);
            return;
        };
        self.open_tab(&url, Placement::AfterActive);
    }

    /// Open the popup (or options page) of an extension pinned to the toolbar.
    pub(super) fn open_pinned_extension(&mut self, id: &str) {
        if self.is_private() || !platform::extensions_supported() || !extensions::id_valid(id) {
            return;
        }
        if self.extension_enabled.get(&id.to_ascii_lowercase()).is_some_and(|enabled| !enabled) {
            return;
        }
        let meta = self
            .pinned_extensions
            .iter()
            .find(|meta| meta.id.eq_ignore_ascii_case(id))
            .cloned()
            .or_else(|| self.extension_store().get(id).cloned());
        let Some(meta) = meta else { return };
        let page = if !meta.popup.is_empty() {
            Some(meta.popup.as_str())
        } else if !meta.options.is_empty() {
            Some(meta.options.as_str())
        } else {
            None
        };
        match page.and_then(|path| extensions::page_url(&meta.id, path)) {
            Some(url) => {
                self.open_tab(&url, Placement::AfterActive);
            }
            None => self.open_internal_with_hash(InternalPage::Settings, "extensions"),
        }
    }

    /// Hide an extension from the toolbar (right-click on its button).
    pub(super) fn unpin_extension(&mut self, id: &str) {
        if self.is_private() || !platform::extensions_supported() || !extensions::id_valid(id) {
            return;
        }
        let mut store = self.extension_store();
        let changed = match store.extensions.iter_mut().find(|meta| meta.id.eq_ignore_ascii_case(id)) {
            Some(meta) => {
                meta.pinned = false;
                true
            }
            None => false,
        };
        if !changed {
            return;
        }
        self.save_extensions(&store);
        self.tell_extension_windows();
        self.refresh_all_extension_views();
    }

    pub(super) fn on_extension_event(&mut self, event: ExtensionEvent) {
        match event {
            ExtensionEvent::Synced { result } => {
                if self.is_private() {
                    return;
                }
                match result {
                    Ok(items) => {
                        self.update_extension_enabled(&items);
                        let mut store = self.extension_store();
                        if store.retain_existing_folders() {
                            self.save_extensions(&store);
                        } else {
                            self.update_pinned_extensions(&store);
                        }
                    }
                    Err(error) => tracing::warn!("could not sync browser extensions: {error}"),
                }
            }
            ExtensionEvent::Listed { reply, result } => {
                if self.is_private() {
                    self.send_extensions(reply.0, reply.1, &[]);
                    return;
                }
                match result {
                    Ok(items) => {
                        // Drop metadata for folders that are gone. A valid folder is
                        // kept even if this engine list is older than another window's
                        // recent add: only forget what cannot be reloaded anyway.
                        let mut store = self.extension_store();
                        if store.retain_existing_folders() {
                            self.save_extensions(&store);
                        } else {
                            self.update_pinned_extensions(&store);
                        }
                        self.update_extension_enabled(&items);
                        self.send_extensions(reply.0, reply.1, &items);
                    }
                    Err(error) => {
                        tracing::warn!("could not list browser extensions: {error}");
                        let message = self.ext_failure(&error);
                        self.send_extension_error(reply.0, reply.1, &message);
                        self.send_extensions(reply.0, reply.1, &[]);
                    }
                }
            }
            ExtensionEvent::Added { reply, folder, manifest, result } => match result {
                Ok(ext) => {
                    let meta = ExtensionMeta {
                        id: ext.id.clone(),
                        name: display_name(&ext, &manifest.name),
                        folder: folder.to_string_lossy().into_owned(),
                        popup: manifest.popup,
                        options: manifest.options,
                        pinned: false,
                        icon: manifest.icon,
                    };
                    let added_name = meta.name.clone();
                    let mut store = self.extension_store();
                    store.upsert(meta);
                    self.save_extensions(&store);
                    self.extension_enabled.insert(ext.id.to_ascii_lowercase(), ext.enabled);
                    self.chrome_dirty = true;
                    self.tell_extension_windows();
                    let message = self.ext_text("settings.extensions.added");
                    self.send_extension_toast(reply.0, reply.1, &format!("{added_name} — {message}"));
                    self.refresh_extension_views(reply);
                }
                Err(error) => {
                    let message = self.ext_failure(&error);
                    self.send_extension_error(reply.0, reply.1, &message);
                }
            },
            ExtensionEvent::Enabled { reply, id, enabled, result } => match result {
                Ok(()) => {
                    if !enabled {
                        self.close_extension_tabs(&id);
                    }
                    self.extension_enabled.insert(id.to_ascii_lowercase(), enabled);
                    self.chrome_dirty = true;
                    self.tell_extension_windows();
                    let key = if enabled { "settings.extensions.enabled" } else { "settings.extensions.disabled" };
                    let message = self.ext_text(key);
                    self.send_extension_toast(reply.0, reply.1, &message);
                    self.refresh_extension_views(reply);
                }
                Err(error) => {
                    let message = self.ext_failure(&error);
                    self.send_extension_error(reply.0, reply.1, &message);
                    self.refresh_extension_views(reply);
                }
            },
            ExtensionEvent::Removed { reply, id, result } => match result {
                Ok(()) => {
                    self.close_extension_tabs(&id);
                    self.extension_enabled.remove(&id.to_ascii_lowercase());
                    self.chrome_dirty = true;
                    let mut store = self.extension_store();
                    if store.remove(&id) {
                        self.save_extensions(&store);
                    } else {
                        self.update_pinned_extensions(&store);
                    }
                    self.tell_extension_windows();
                    let message = self.ext_text("settings.extensions.removed");
                    self.send_extension_toast(reply.0, reply.1, &message);
                    self.refresh_extension_views(reply);
                }
                Err(error) => {
                    let message = self.ext_failure(&error);
                    self.send_extension_error(reply.0, reply.1, &message);
                    self.refresh_extension_views(reply);
                }
            },
            ExtensionEvent::Reloaded { reply, previous_id, folder, manifest, result } => match result {
                Ok(ext) => {
                    self.close_extension_tabs(&previous_id);
                    if !previous_id.eq_ignore_ascii_case(&ext.id) {
                        self.close_extension_tabs(&ext.id);
                    }
                    let mut store = self.extension_store();
                    let old = store.get(&previous_id).cloned();
                    let mut meta = ExtensionMeta {
                        id: ext.id.clone(),
                        name: display_name(&ext, &manifest.name),
                        folder: folder.to_string_lossy().into_owned(),
                        popup: manifest.popup,
                        options: manifest.options,
                        pinned: old.as_ref().is_some_and(|meta| meta.pinned),
                        icon: manifest.icon,
                    };
                    if meta.icon.is_empty()
                        && let Some(old) = &old
                    {
                        meta.icon = old.icon.clone();
                    }
                    if !previous_id.eq_ignore_ascii_case(&ext.id) {
                        store.remove(&previous_id);
                        self.extension_enabled.remove(&previous_id.to_ascii_lowercase());
                    }
                    store.upsert(meta);
                    self.extension_enabled.insert(ext.id.to_ascii_lowercase(), ext.enabled);
                    self.chrome_dirty = true;
                    self.save_extensions(&store);
                    self.tell_extension_windows();
                    let message = self.ext_text("settings.extensions.reloaded");
                    self.send_extension_toast(reply.0, reply.1, &message);
                    self.refresh_extension_views(reply);
                }
                Err(error) => {
                    let message = self.ext_failure(&error);
                    self.send_extension_error(reply.0, reply.1, &message);
                    self.refresh_extension_views(reply);
                }
            },
            ExtensionEvent::Unpacked { id, result } => match result {
                Ok((staging, manifest)) => self.finish_downloaded_crx(id, staging, manifest),
                Err(key) => {
                    let message = self.ext_text(&key);
                    self.extension_install_failed(&message);
                }
            },
            ExtensionEvent::Installed { folder, backup, manifest, previous_id, retry_add, result } => match result {
                Ok(ext) => {
                    let mut store = self.extension_store();
                    let old = previous_id.as_deref().and_then(|id| store.get(id)).cloned();
                    let mut meta = ExtensionMeta {
                        id: ext.id.clone(),
                        name: display_name(&ext, &manifest.name),
                        folder: folder.to_string_lossy().into_owned(),
                        popup: manifest.popup,
                        options: manifest.options,
                        pinned: old.as_ref().is_some_and(|meta| meta.pinned),
                        icon: manifest.icon,
                    };
                    if meta.icon.is_empty()
                        && let Some(old) = &old
                    {
                        meta.icon = old.icon.clone();
                    }
                    let added_name = meta.name.clone();
                    if let Some(previous) = &previous_id
                        && !previous.eq_ignore_ascii_case(&ext.id)
                    {
                        store.remove(previous);
                        self.extension_enabled.remove(&previous.to_ascii_lowercase());
                    }
                    let existed = previous_id.is_some() || store.get(&ext.id).is_some();
                    store.upsert(meta);
                    self.extension_enabled.insert(ext.id.to_ascii_lowercase(), ext.enabled);
                    self.chrome_dirty = true;
                    self.save_extensions(&store);
                    self.tell_extension_windows();
                    if let Some(backup) = backup {
                        let _ = std::fs::remove_dir_all(backup);
                    }
                    let key = if existed { "settings.extensions.reloaded" } else { "settings.extensions.added" };
                    let message = format!("{added_name} — {}", self.ext_text(key));
                    self.toast_extension_views(&message);
                    self.show_chrome_toast(&message);
                    self.refresh_all_extension_views();
                }
                Err(error) => {
                    if retry_add {
                        let proxy = self.proxy.clone();
                        let window = self.views.window_id();
                        let event_folder = folder.clone();
                        self.views.engine().extensions_add(&folder, move |result| {
                            let _ = proxy.send_event(UserEvent::Extensions {
                                window,
                                event: ExtensionEvent::Installed {
                                    folder: event_folder,
                                    backup,
                                    manifest,
                                    previous_id,
                                    retry_add: false,
                                    result,
                                },
                            });
                        });
                        return;
                    }
                    if let Some(backup) = &backup {
                        let _ = std::fs::remove_dir_all(&folder);
                        if let Err(error) = std::fs::rename(backup, &folder) {
                            tracing::warn!("could not restore the old extension folder: {error}");
                        }
                    } else {
                        let _ = std::fs::remove_dir_all(&folder);
                    }
                    let message = self.ext_failure(&error);
                    self.extension_install_failed(&message);
                    self.refresh_all_extension_views();
                }
            },
        }
    }
}
