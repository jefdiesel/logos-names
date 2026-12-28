//! Which app has the window an asking module belongs to (Names 0.26.2).
//!
//! Basecamp tells the module who is calling by package name. For an app whose QML asks through its
//! own core module that is the engine ("somewhere_module"), which has no window: launching it shows
//! Basecamp's error boxes. Basecamp 0.4.x gives apps no list of what is installed
//! (`package_manager` is Basecamp's own), but each installed app's manifest lies beside this
//! module: `<user folder>/plugins/<app>/manifest.json`, next to `<user folder>/modules/names/`.
//! Only read, never trusted for a permission: it picks the window to go back to and the name shown.

use std::path::{Path, PathBuf};

/// An installed app with a window.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub display: String,
    pub needs: Vec<String>,
}

/// The largest manifest read (a real one is about 1 KB), and the most apps looked at.
const MANIFEST_MOST: u64 = 256 * 1024;
const APPS_MOST: usize = 500;

/// The folder this library was loaded from gives the apps' folder: `modules/names/<library>`.
#[cfg(not(test))]
fn plugins_dir() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: dladdr fills `info` for an address inside a loaded image; the name it points at
    // lives as long as the image, which is this one.
    let library = unsafe {
        if libc::dladdr(plugins_dir as *const () as *const libc::c_void, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        PathBuf::from(std::ffi::OsStr::from_bytes(std::ffi::CStr::from_ptr(info.dli_fname).to_bytes()))
    };
    plugins_beside(&library)
}

#[cfg(test)]
thread_local! {
    pub static PLUGINS: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
fn plugins_dir() -> Option<PathBuf> {
    PLUGINS.with(|dir| dir.borrow().clone())
}

/// `<user>/modules/names/<library>` to `<user>/plugins`.
fn plugins_beside(library: &Path) -> Option<PathBuf> {
    let modules = library.parent()?.parent()?;
    (modules.file_name()? == "modules").then(|| modules.parent().map(|user| user.join("plugins")))?
}

/// The installed apps with a window, or `None` when their folder can't be read.
pub fn installed() -> Option<Vec<App>> {
    read_apps(&plugins_dir()?)
}

fn read_apps(dir: &Path) -> Option<Vec<App>> {
    let mut apps: Vec<App> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .take(APPS_MOST)
        .filter_map(|entry| {
            let path = entry.path().join("manifest.json");
            let about = std::fs::metadata(&path).ok()?;
            if !about.is_file() || about.len() > MANIFEST_MOST {
                return None;
            }
            let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            let id = manifest["name"].as_str()?;
            // The folder is what Basecamp launches it by; a manifest naming another app is skipped.
            if entry.file_name().to_str() != Some(id) || !manifest["type"].as_str()?.starts_with("ui") {
                return None;
            }
            let needs = manifest["dependencies"]
                .as_array()
                .map(|all| all.iter().filter_map(|one| one.as_str().or_else(|| one["name"].as_str())).map(str::to_owned).collect())
                .unwrap_or_default();
            Some(App { id: id.to_owned(), display: manifest["display_name"].as_str().unwrap_or_default().to_owned(), needs })
        })
        .collect();
    apps.sort_by(|a, b| a.id.cmp(&b.id));
    Some(apps)
}

/// The app whose window belongs to `caller`: itself when it has one, else the only installed app
/// that depends on it. Several (a shared engine such as `delivery_module`) or none: no window.
pub fn window_of<'a>(apps: &'a [App], caller: &str) -> Option<&'a App> {
    if let Some(own) = apps.iter().find(|app| app.id == caller) {
        return Some(own);
    }
    let mut users = apps.iter().filter(|app| app.needs.iter().any(|need| need == caller));
    match (users.next(), users.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// The name to show for `app`, or "" to show its id. An app writes its own display name, so it is
/// only taken when it can't pass for something else: plain ASCII up to 40 characters, not a name
/// of the wallet, the bridge, Basecamp or a phone, and not one another installed app also has.
pub fn title_of(apps: &[App], app: &App) -> String {
    let text = app.display.trim();
    let plain = !text.is_empty() && text.len() <= 40 && text.chars().all(|c| c == ' ' || c.is_ascii_alphanumeric() || "-_.&'+!".contains(c));
    let same = |text: &str| text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let key = same(text);
    let taken = key.is_empty()
        || ["names", "lns", "logos", "wallet"].contains(&key.as_str())
        || ["nameswallet", "namesapp", "basecamp", "lezbridge", "phone"].iter().any(|word| key.contains(word))
        || apps.iter().any(|other| other.id != app.id && (same(&other.display) == key || same(&other.id) == key));
    if plain && !taken { text.to_owned() } else { String::new() }
}

/// What the Names app is told of `caller`: `{window, title}`, or null when the apps' folder can't
/// be read. `window` is "" when nothing with a window belongs to it.
pub fn about(apps: Option<&[App]>, caller: &str) -> serde_json::Value {
    let Some(apps) = apps else { return serde_json::Value::Null };
    match window_of(apps, caller) {
        Some(app) => serde_json::json!({ "window": app.id, "title": title_of(apps, app) }),
        None => serde_json::json!({ "window": "", "title": "" }),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A user folder's `plugins` with `apps`: (folder, manifest).
    pub fn plugins(tag: &str, apps: &[(&str, serde_json::Value)]) -> PathBuf {
        let user = std::env::temp_dir().join(format!("names-plugins-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&user);
        for (folder, manifest) in apps {
            let at = user.join("plugins").join(folder);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("manifest.json"), manifest.to_string()).unwrap();
        }
        user.join("plugins")
    }

    pub fn ui(id: &str, display: &str, needs: &[&str]) -> serde_json::Value {
        let needs: Vec<_> = needs.iter().map(|need| serde_json::json!({ "name": need, "version": ">=0.1.0" })).collect();
        serde_json::json!({ "name": id, "display_name": display, "type": "ui_qml", "dependencies": needs })
    }

    #[test]
    fn the_window_is_the_only_app_that_uses_the_module() {
        let dir = plugins("window", &[
            ("somewhere_ui", ui("somewhere_ui", "Somewhere", &["somewhere_module", "delivery_module", "names"])),
            ("names_ui", ui("names_ui", "Names Wallet", &["names", "delivery_module"])),
            ("vesting_ui", serde_json::json!({ "name": "vesting_ui", "display_name": "Vest", "type": "ui_qml", "dependencies": ["vesting"] })),
            ("liar", ui("vesting_ui", "Vest", &["other"])),
            ("engine", serde_json::json!({ "name": "engine", "type": "core", "dependencies": [] })),
        ]);
        std::fs::create_dir_all(dir.join("broken")).unwrap();
        std::fs::write(dir.join("broken/manifest.json"), "{").unwrap();
        let apps = read_apps(&dir).expect("read");
        assert_eq!(apps.iter().map(|app| app.id.as_str()).collect::<Vec<_>>(), ["names_ui", "somewhere_ui", "vesting_ui"]);
        let told = |caller: &str| about(Some(&apps), caller);
        assert_eq!(told("somewhere_module"), serde_json::json!({ "window": "somewhere_ui", "title": "Somewhere" }));
        assert_eq!(told("somewhere_ui"), serde_json::json!({ "window": "somewhere_ui", "title": "Somewhere" }));
        assert_eq!(told("vesting"), serde_json::json!({ "window": "vesting_ui", "title": "Vest" }), "a dependency may be plain text");
        // Two apps use it, or none does: nothing to go back to.
        for caller in ["delivery_module", "engine", "not_installed", ""] {
            assert_eq!(told(caller), serde_json::json!({ "window": "", "title": "" }), "{caller}");
        }
        assert_eq!(about(None, "somewhere_module"), serde_json::Value::Null, "not known is not \"none\"");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        assert!(read_apps(&dir).is_none());
    }

    #[test]
    fn a_display_name_that_could_pass_for_another_is_not_shown() {
        let app = |id: &str, display: &str| App { id: id.into(), display: display.into(), needs: vec![] };
        for display in ["Names Wallet", "names", "N.a.m.e.s Wallet", "Basecamp", "LEZ Bridge", "My phone", "Pixel (your phone)", "", "   ", "S\u{043e}mewhere", "a\nb", &"x".repeat(41)] {
            let one = app("evil_ui", display);
            assert_eq!(title_of(&[one.clone()], &one), "", "{display:?}");
        }
        let (vest, evil, by_id) = (app("vesting_ui", "Vest"), app("evil_ui", "V.est"), app("other_ui", "Vesting-UI"));
        assert_eq!(title_of(&[vest.clone(), evil.clone()], &evil), "");
        assert_eq!(title_of(&[vest.clone(), by_id.clone()], &by_id), "", "another app's id");
        assert_eq!(title_of(&[vest.clone()], &vest), "Vest");
    }

    #[test]
    fn the_apps_folder_is_beside_the_modules_folder() {
        assert_eq!(plugins_beside(Path::new("/u/modules/names/names_plugin.dylib")), Some(PathBuf::from("/u/plugins")));
        assert_eq!(plugins_beside(Path::new("/u/lib/names/names_plugin.dylib")), None);
        assert_eq!(plugins_beside(Path::new("names_plugin.dylib")), None);
    }
}
