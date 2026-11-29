//! The macOS menu bar: the structure follows Tauri 2's default menu (tauri 2.11's `Menu::default`), each item's text follows the UI language (docs/I18N.md).
//! Tauri's default one uses muda's hard-coded English (Hide NexusVL, Quit NexusVL, Edit, Copy, ...), which stays English even in a non-English UI, so we build our own.
//!
//! - Built once at startup (main.rs's `Builder::menu`, by which point the UI language is already set from the settings); after the language changes in the settings (`set_settings` receives `language`) it is rebuilt and swapped in.
//! - The window menu and help menu use the same ids Tauri recognises (`WINDOW_SUBMENU_ID`, `HELP_SUBMENU_ID`) as the default menu: when the menu is installed Tauri sets them as the system
//!   windowsMenu / helpMenu (the window list and the search box under Help are added by the system).
//! - Compared with Tauri's default menu we add one extra entry, "Show All", matching the standard macOS application menu (Hide NexusVL, Hide Others, Show All).
//! - A few spots the system manages itself are not ours: the "Start Dictation" and "Emoji & Symbols" items the system adds to the Edit menu, the "Enter / Exit Full Screen" toggle the system swaps in,
//!   and the items inside "Services". They are shown in the language macOS picked for NexusVL (Info.plist's CFBundleLocalizations, fixed at launch), so when NexusVL's settings language is "Follow System"
//!   they match the UI; when a different language is chosen inside NexusVL they do not follow.
//!
//! macOS only (other platforms have no such menu, so we leave them as-is).

use nexusvl_core::tr;
use tauri::menu::{AboutMetadata, Menu, PredefinedMenuItem, Submenu, HELP_SUBMENU_ID, WINDOW_SUBMENU_ID};
use tauri::{AppHandle, Wry};

/// The text of each menu bar item (in the current UI language). The original was macOS Simplified Chinese wording; the English follows Apple's spelling.
struct Labels {
    about: String,
    services: String,
    hide: String,
    hide_others: String,
    show_all: String,
    quit: String,
    file: String,
    close_window: String,
    edit: String,
    undo: String,
    redo: String,
    cut: String,
    copy: String,
    paste: String,
    select_all: String,
    view: String,
    fullscreen: String,
    window: String,
    minimize: String,
    zoom: String,
    help: String,
}

impl Labels {
    fn now() -> Labels {
        Labels {
            about: tr!("About NexusVL§macOS menu bar"),
            services: tr!("Services§macOS menu bar"),
            hide: tr!("Hide NexusVL§macOS menu bar"),
            hide_others: tr!("Hide Others§macOS menu bar"),
            show_all: tr!("Show All§macOS menu bar"),
            quit: tr!("Quit NexusVL§macOS menu bar"),
            file: tr!("File§macOS menu bar"),
            close_window: tr!("Close Window§macOS menu bar"),
            edit: tr!("Edit§macOS menu bar"),
            undo: tr!("Undo§macOS menu bar"),
            redo: tr!("Redo§macOS menu bar"),
            cut: tr!("Cut§macOS menu bar"),
            copy: tr!("Copy§macOS menu bar"),
            paste: tr!("Paste§macOS menu bar"),
            select_all: tr!("Select All§macOS menu bar"),
            view: tr!("View§macOS menu bar"),
            fullscreen: tr!("Enter Full Screen§macOS menu bar"),
            window: tr!("Window§macOS menu bar"),
            minimize: tr!("Minimize§macOS menu bar"),
            zoom: tr!("Zoom§macOS menu bar"),
            help: tr!("Help§macOS menu bar"),
        }
    }
}

/// Build the menu bar in the current UI language
pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let l = Labels::now();
    let pkg = app.package_info();
    let config = app.config();
    // Name, version and copyright in the "About" window: taken from tauri.conf.json, same as Tauri's default menu
    let about = AboutMetadata {
        name: Some(pkg.name.clone()),
        version: Some(pkg.version.to_string()),
        copyright: config.bundle.copyright.clone(),
        authors: config.bundle.publisher.clone().map(|p| vec![p]),
        ..Default::default()
    };
    let window_menu = Submenu::with_id_and_items(
        app,
        WINDOW_SUBMENU_ID,
        &l.window,
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some(l.minimize.as_str()))?,
            &PredefinedMenuItem::maximize(app, Some(l.zoom.as_str()))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, Some(l.close_window.as_str()))?,
        ],
    )?;
    let help_menu = Submenu::with_id_and_items(app, HELP_SUBMENU_ID, &l.help, true, &[])?;
    Menu::with_items(
        app,
        &[
            // Application menu: the title shown on the menu bar is replaced by the system with the program name
            &Submenu::with_items(
                app,
                &pkg.name,
                true,
                &[
                    &PredefinedMenuItem::about(app, Some(l.about.as_str()), Some(about))?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::services(app, Some(l.services.as_str()))?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::hide(app, Some(l.hide.as_str()))?,
                    &PredefinedMenuItem::hide_others(app, Some(l.hide_others.as_str()))?,
                    &PredefinedMenuItem::show_all(app, Some(l.show_all.as_str()))?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::quit(app, Some(l.quit.as_str()))?,
                ],
            )?,
            &Submenu::with_items(app, &l.file, true, &[&PredefinedMenuItem::close_window(app, Some(l.close_window.as_str()))?])?,
            &Submenu::with_items(
                app,
                &l.edit,
                true,
                &[
                    &PredefinedMenuItem::undo(app, Some(l.undo.as_str()))?,
                    &PredefinedMenuItem::redo(app, Some(l.redo.as_str()))?,
                    &PredefinedMenuItem::separator(app)?,
                    &PredefinedMenuItem::cut(app, Some(l.cut.as_str()))?,
                    &PredefinedMenuItem::copy(app, Some(l.copy.as_str()))?,
                    &PredefinedMenuItem::paste(app, Some(l.paste.as_str()))?,
                    &PredefinedMenuItem::select_all(app, Some(l.select_all.as_str()))?,
                ],
            )?,
            &Submenu::with_items(app, &l.view, true, &[&PredefinedMenuItem::fullscreen(app, Some(l.fullscreen.as_str()))?])?,
            &window_menu,
            &help_menu,
        ],
    )
}

/// At startup (main.rs's `Builder::menu`): if it fails, fall back to Tauri's default English menu, so the menu bar never keeps the app from opening
pub fn initial(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    build(app).or_else(|err| {
        tracing::warn!("Failed to build the menu bar, falling back to Tauri's default: {err}");
        Menu::default(app)
    })
}

/// After the UI language changes in the settings: rebuild the menu bar in the new language and swap it in (Tauri removes the old menu from the system)
pub fn apply(app: &AppHandle) {
    if let Err(err) = build(app).and_then(|m| app.set_menu(m)) {
        tracing::warn!("Failed to rebuild the menu bar in the new language: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::Labels;
    use nexusvl_core::i18n::{with_lang, Lang};

    /// In menu order, left to right, top to bottom
    fn all(l: &Labels) -> [&str; 21] {
        [
            &l.about, &l.services, &l.hide, &l.hide_others, &l.show_all, &l.quit, &l.file, &l.close_window, &l.edit, &l.undo, &l.redo, &l.cut, &l.copy, &l.paste,
            &l.select_all, &l.view, &l.fullscreen, &l.window, &l.minimize, &l.zoom, &l.help,
        ]
        .map(String::as_str)
    }

    /// English follows Apple's spelling (every English label must exist in the English dictionary; otherwise it falls back to the source text)
    #[test]
    fn labels_follow_language() {
        let en = with_lang(Lang::En, Labels::now);
        assert_eq!(
            all(&en),
            [
                "About NexusVL", "Services", "Hide NexusVL", "Hide Others", "Show All", "Quit NexusVL", "File", "Close Window", "Edit", "Undo", "Redo", "Cut", "Copy", "Paste", "Select All",
                "View", "Enter Full Screen", "Window", "Minimize", "Zoom", "Help"
            ]
        );
    }
}
