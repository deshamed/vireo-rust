//! Windows browser extensions through WebView2's `ICoreWebView2Profile7`.
//!
//! WebView2 loads an unpacked extension from a folder that the person chose;
//! it does not copy the files. Vireo calls these APIs only from normal-profile
//! windows (private windows disable extensions) and never lets a web page pass
//! an arbitrary path: the folder comes from the native folder picker and page
//! URLs come from validated manifest metadata.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler,
    ProfileGetBrowserExtensionsCompletedHandler, take_pwstr,
};
use windows::core::{BOOL, HSTRING, Interface, PWSTR};

use super::{Engine, EngineExtension};
use crate::extensions::MIN_WEBVIEW2;

type Done<T> = Box<dyn FnOnce(Result<T, String>)>;
type Slot<T> = Rc<RefCell<Option<Done<T>>>>;

fn shared<T: 'static>(done: impl FnOnce(Result<T, String>) + 'static) -> Slot<T> {
    Rc::new(RefCell::new(Some(Box::new(done))))
}

fn finish<T>(slot: &Slot<T>, value: Result<T, String>) {
    if let Some(done) = slot.borrow_mut().take() {
        done(value);
    }
}

fn version_parts(version: &str) -> Vec<u32> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .take(4)
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect()
}

fn version_at_least(version: &str, minimum: &str) -> bool {
    let have = version_parts(version);
    let need = version_parts(minimum);
    for index in 0..have.len().max(need.len()) {
        let a = have.get(index).copied().unwrap_or(0);
        let b = need.get(index).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    true
}

/// Whether this machine's WebView2 runtime can load browser extensions.
pub fn extensions_supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| wry::webview_version().is_ok_and(|version| version_at_least(&version, MIN_WEBVIEW2)))
}

fn extension_error(error: windows::core::Error) -> String {
    let code = error.code().0 as u32;
    match code {
        0x8007_0002 => "the extension folder was not found".to_string(),
        0x8007_0003 => "the extension folder could not be read".to_string(),
        0x8007_0005 => "Windows denied access to the extension folder".to_string(),
        0x8007_0032 => "browser extensions are disabled in this session".to_string(),
        0x8007_0057 => "the extension folder is not a valid extension".to_string(),
        _ => {
            let message = error.message();
            if message.trim().is_empty() { format!("WebView2 error 0x{code:08X}") } else { message }
        }
    }
}

fn extension_profile(chrome: &ICoreWebView2) -> Result<ICoreWebView2Profile7, String> {
    // SAFETY: live COM objects on the thread that made the web view.
    unsafe {
        chrome
            .cast::<ICoreWebView2_13>()
            .and_then(|view| view.Profile())
            .and_then(|profile| profile.cast::<ICoreWebView2Profile7>())
    }
    .map_err(|e| {
        format!(
            "this WebView2 runtime does not support browser extensions (needs {MIN_WEBVIEW2} or newer): {}",
            extension_error(e)
        )
    })
}

fn extension_text(ext: &ICoreWebView2BrowserExtension, get: unsafe fn(&ICoreWebView2BrowserExtension, *mut PWSTR) -> windows::core::Result<()>) -> Result<String, String> {
    let mut raw = PWSTR::null();
    // SAFETY: the engine writes a CoTaskMem string; `take_pwstr` frees it.
    unsafe { get(ext, &mut raw) }.map_err(extension_error)?;
    Ok(take_pwstr(raw))
}

fn read_extension(ext: &ICoreWebView2BrowserExtension) -> Result<EngineExtension, String> {
    let id = extension_text(ext, |e, out| unsafe { e.Id(out) })?;
    let name = extension_text(ext, |e, out| unsafe { e.Name(out) }).unwrap_or_default();
    let mut enabled = BOOL::default();
    // SAFETY: a live COM object and a valid out pointer.
    unsafe { ext.IsEnabled(&mut enabled) }.map_err(extension_error)?;
    Ok(EngineExtension { id, name, enabled: enabled.as_bool() })
}

fn raw_extensions(chrome: &ICoreWebView2, done: impl FnOnce(Result<Vec<ICoreWebView2BrowserExtension>, String>) + 'static) {
    let slot = shared(done);
    let profile = match extension_profile(chrome) {
        Ok(profile) => profile,
        Err(error) => {
            finish(&slot, Err(error));
            return;
        }
    };
    let callback_slot = Rc::clone(&slot);
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
        let outcome = (|| {
            result.map_err(extension_error)?;
            let list = list.ok_or_else(|| "WebView2 returned no extension list".to_string())?;
            let mut count = 0u32;
            // SAFETY: a live COM list and a valid out pointer.
            unsafe { list.Count(&mut count) }.map_err(extension_error)?;
            let mut items = Vec::new();
            for index in 0..count.min(256) {
                // SAFETY: `index` is below the count that the list just reported.
                let ext = unsafe { list.GetValueAtIndex(index) }.map_err(extension_error)?;
                items.push(ext);
            }
            Ok(items)
        })();
        finish(&callback_slot, outcome);
        Ok(())
    }));
    // SAFETY: a live COM profile and callback on the UI thread.
    if let Err(e) = unsafe { profile.GetBrowserExtensions(&handler) } {
        finish(&slot, Err(extension_error(e)));
    }
}

fn find_extension(
    chrome: &ICoreWebView2,
    id: &str,
    done: impl FnOnce(Result<ICoreWebView2BrowserExtension, String>) + 'static,
) {
    let wanted = id.to_string();
    raw_extensions(chrome, move |result| {
        let outcome = (|| {
            let items = result?;
            for ext in items {
                let found = extension_text(&ext, |e, out| unsafe { e.Id(out) })?;
                if found.eq_ignore_ascii_case(&wanted) {
                    return Ok(ext);
                }
            }
            Err("the extension is not loaded in this window".to_string())
        })();
        done(outcome);
    });
}

fn add_object(
    chrome: &ICoreWebView2,
    folder: &Path,
    done: impl FnOnce(Result<ICoreWebView2BrowserExtension, String>) + 'static,
) {
    let slot = shared(done);
    let profile = match extension_profile(chrome) {
        Ok(profile) => profile,
        Err(error) => {
            finish(&slot, Err(error));
            return;
        }
    };
    let callback_slot = Rc::clone(&slot);
    let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, extension| {
        let outcome = (|| {
            result.map_err(extension_error)?;
            extension.ok_or_else(|| "WebView2 did not return the added extension".to_string())
        })();
        finish(&callback_slot, outcome);
        Ok(())
    }));
    // SAFETY: live COM objects and a valid UTF-16 path for the duration of the call.
    if let Err(e) = unsafe { profile.AddBrowserExtension(&HSTRING::from(folder.as_os_str()), &handler) } {
        finish(&slot, Err(extension_error(e)));
    }
}

fn add_raw(chrome: &ICoreWebView2, folder: &Path, done: impl FnOnce(Result<EngineExtension, String>) + 'static) {
    add_object(chrome, folder, move |result| done(result.and_then(|ext| read_extension(&ext))));
}

fn enable_object(ext: &ICoreWebView2BrowserExtension, enabled: bool, done: impl FnOnce(Result<(), String>) + 'static) {
    let slot = shared(done);
    let callback_slot = Rc::clone(&slot);
    let handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
        finish(&callback_slot, result.map_err(extension_error));
        Ok(())
    }));
    // SAFETY: live COM objects on the UI thread.
    if let Err(e) = unsafe { ext.Enable(enabled, &handler) } {
        finish(&slot, Err(extension_error(e)));
    }
}

impl Engine {
    pub fn extensions_list(&self, done: impl FnOnce(Result<Vec<EngineExtension>, String>) + 'static) {
        raw_extensions(&self.chrome, move |result| {
            done(result.and_then(|items| items.iter().map(read_extension).collect()));
        });
    }

    pub fn extensions_add(&self, folder: &Path, done: impl FnOnce(Result<EngineExtension, String>) + 'static) {
        add_raw(&self.chrome, folder, done);
    }

    pub fn extensions_set_enabled(&self, id: &str, enabled: bool, done: impl FnOnce(Result<(), String>) + 'static) {
        let slot = shared(done);
        find_extension(&self.chrome, id, move |found| {
            let ext = match found {
                Ok(ext) => ext,
                Err(error) => {
                    finish(&slot, Err(error));
                    return;
                }
            };
            enable_object(&ext, enabled, move |result| finish(&slot, result));
        });
    }

    pub fn extensions_remove(&self, id: &str, done: impl FnOnce(Result<(), String>) + 'static) {
        let slot = shared(done);
        find_extension(&self.chrome, id, move |found| {
            let ext = match found {
                Ok(ext) => ext,
                Err(error) => {
                    finish(&slot, Err(error));
                    return;
                }
            };
            let callback_slot = Rc::clone(&slot);
            let handler = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |result| {
                finish(&callback_slot, result.map_err(extension_error));
                Ok(())
            }));
            // SAFETY: live COM objects on the UI thread.
            if let Err(e) = unsafe { ext.Remove(&handler) } {
                finish(&slot, Err(extension_error(e)));
            }
        });
    }

    /// Remove and add the extension from the same folder again, so manifest
    /// changes are picked up without a restart. A disabled extension stays off.
    pub fn extensions_reload(
        &self,
        id: &str,
        folder: &Path,
        done: impl FnOnce(Result<EngineExtension, String>) + 'static,
    ) {
        let slot = shared(done);
        let chrome = self.chrome.clone();
        let folder = folder.to_path_buf();
        find_extension(&self.chrome, id, move |found| {
            let ext = match found {
                Ok(ext) => ext,
                Err(error) => {
                    finish(&slot, Err(error));
                    return;
                }
            };
            let was_enabled = match read_extension(&ext) {
                Ok(info) => info.enabled,
                Err(error) => {
                    finish(&slot, Err(error));
                    return;
                }
            };
            let callback_slot = Rc::clone(&slot);
            let chrome = chrome.clone();
            let folder = folder.clone();
            let handler = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |result| {
                if let Err(e) = result {
                    finish(&callback_slot, Err(extension_error(e)));
                    return Ok(());
                }
                let callback_slot = Rc::clone(&callback_slot);
                let folder = folder.clone();
                add_object(&chrome, &folder, move |result| {
                    let added = match result {
                        Ok(added) => added,
                        Err(error) => {
                            finish(&callback_slot, Err(error));
                            return;
                        }
                    };
                    if was_enabled {
                        finish(&callback_slot, read_extension(&added));
                        return;
                    }
                    let outer = Rc::clone(&callback_slot);
                    let kept = added.clone();
                    enable_object(&added, false, move |enabled_result| match enabled_result {
                        Ok(()) => finish(&outer, read_extension(&kept)),
                        Err(error) => finish(
                            &outer,
                            Err(format!("the extension was reloaded but could not be turned off again: {error}")),
                        ),
                    });
                });
                Ok(())
            }));
            // SAFETY: live COM objects on the UI thread.
            if let Err(e) = unsafe { ext.Remove(&handler) } {
                finish(&slot, Err(extension_error(e)));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_version_comparison_uses_four_parts() {
        assert!(version_at_least("120.0.2210.55", "120.0.2210.55"));
        assert!(version_at_least("159.0.4402.78", "120.0.2210.55"));
        assert!(version_at_least("120.0.2211.0", "120.0.2210.55"));
        assert!(!version_at_least("119.0.9999.99", "120.0.2210.55"));
        assert!(!version_at_least("120.0.2210.54", "120.0.2210.55"));
        assert!(version_at_least("121.0", "120.0.2210.55"));
    }
}
