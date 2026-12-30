//! Browser extensions in the Settings page: list, add, enable, remove, reload,
//! and open popup/options pages. The engine callbacks come back as
//! [`UserEvent::Extensions`].
//!
//! Extension metadata lives in one file of the normal profile
//! (`config/extensions.json`), shared by every window. Each operation reads
//! that file fresh and saves it again, so a second window cannot hide or
//! overwrite what another window added.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Browser, UserEvent};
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

    fn save_extensions(&self, store: &ExtensionStore) {
        if !self.is_private() && self.storage_policy.allows_config_write() {
            self.save_file(self.paths.extensions_file(), store);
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

    pub(super) fn on_extension_event(&mut self, event: ExtensionEvent) {
        match event {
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
                        }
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
                    };
                    let added_name = meta.name.clone();
                    let mut store = self.extension_store();
                    store.upsert(meta);
                    self.save_extensions(&store);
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
                    let mut store = self.extension_store();
                    if store.remove(&id) {
                        self.save_extensions(&store);
                    }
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
                    let meta = ExtensionMeta {
                        id: ext.id.clone(),
                        name: display_name(&ext, &manifest.name),
                        folder: folder.to_string_lossy().into_owned(),
                        popup: manifest.popup,
                        options: manifest.options,
                    };
                    let mut store = self.extension_store();
                    if !previous_id.eq_ignore_ascii_case(&ext.id) {
                        store.remove(&previous_id);
                    }
                    store.upsert(meta);
                    self.save_extensions(&store);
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
        }
    }
}
