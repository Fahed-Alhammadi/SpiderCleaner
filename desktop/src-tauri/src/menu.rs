//! The menu bar of the Mac app. Windows and Linux get no menu bar.
//!
//! A Mac app needs the app menu (About, Settings, Hide, Quit) and the standard Edit menu:
//! without an Edit menu ⌘C, ⌘V, ⌘X and ⌘A do nothing in the text fields of a web view.
//!
//! "About SpiderCleaner" and "Settings..." tell the window to show that screen. Quit is the
//! app's own item, not the system's: it asks the app to exit, and the app refuses while a job
//! runs.

use crate::dto::NavTarget;
use tauri::menu::MenuEvent;
#[cfg(target_os = "macos")]
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Runtime};

pub const ABOUT: &str = "about";
pub const SETTINGS: &str = "settings";
pub const QUIT: &str = "quit";

/// What a menu item of the app's own does. `None` for an item of the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Navigate(NavTarget),
    Quit,
}

pub fn action_for(id: &str) -> Option<MenuAction> {
    match id {
        ABOUT => Some(MenuAction::Navigate(NavTarget::About)),
        SETTINGS => Some(MenuAction::Navigate(NavTarget::Settings)),
        QUIT => Some(MenuAction::Quit),
        _ => None,
    }
}

pub fn on_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    match action_for(event.id().as_ref()) {
        Some(MenuAction::Navigate(to)) => {
            crate::raise(app);
            crate::events::navigate(app, to);
        }
        Some(MenuAction::Quit) => {
            if crate::must_stay_open(app) {
                // The app does not cancel a job by itself, and it does not leave one behind.
                crate::tell_job_still_running(app);
            } else {
                app.exit(0);
            }
        }
        None => {}
    }
}

#[cfg(target_os = "macos")]
pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let name = app.package_info().name.clone();
    let about = MenuItemBuilder::with_id(ABOUT, format!("About {name}")).build(app)?;
    let settings = MenuItemBuilder::with_id(SETTINGS, "Settings...")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let quit = MenuItemBuilder::with_id(QUIT, format!("Quit {name}"))
        .accelerator("CmdOrCtrl+Q")
        .build(app)?;
    let app_menu = SubmenuBuilder::new(app, &name)
        .item(&about)
        .separator()
        .item(&settings)
        .separator()
        .item(&PredefinedMenuItem::services(app, None)?)
        .separator()
        .item(&PredefinedMenuItem::hide(app, None)?)
        .item(&PredefinedMenuItem::hide_others(app, None)?)
        .item(&PredefinedMenuItem::show_all(app, None)?)
        .separator()
        .item(&quit)
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .item(&PredefinedMenuItem::undo(app, None)?)
        .item(&PredefinedMenuItem::redo(app, None)?)
        .separator()
        .item(&PredefinedMenuItem::cut(app, None)?)
        .item(&PredefinedMenuItem::copy(app, None)?)
        .item(&PredefinedMenuItem::paste(app, None)?)
        .item(&PredefinedMenuItem::select_all(app, None)?)
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .item(&PredefinedMenuItem::minimize(app, None)?)
        .item(&PredefinedMenuItem::maximize(app, None)?)
        .separator()
        .item(&PredefinedMenuItem::close_window(app, None)?)
        .build()?;
    MenuBuilder::new(app)
        .items(&[&app_menu, &edit, &window])
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_own_menu_items_lead_somewhere() {
        assert_eq!(
            action_for(ABOUT),
            Some(MenuAction::Navigate(NavTarget::About))
        );
        assert_eq!(
            action_for(SETTINGS),
            Some(MenuAction::Navigate(NavTarget::Settings))
        );
        assert_eq!(action_for(QUIT), Some(MenuAction::Quit));
        assert_eq!(action_for("copy"), None);
    }
}
