//! The confirmation dialog on Linux, built with GTK itself.
//!
//! Why not a ready-made message box: one that adds its buttons without naming a default gives
//! the focus to the first button, so the Return key and the space bar press it. Here each
//! button has its own response, the dialog names its default, and only the response of the
//! confirming button is a yes. Escape, the close button of the window and a dialog that goes
//! away for any other reason are a no.
//!
//! This file uses GTK and nothing of the app, so it can be run by itself under a test display.

use gtk::prelude::*;
use std::cell::Cell;

/// What one dialog shows.
pub struct Spec<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub confirm: &'a str,
    pub cancel: &'a str,
    /// True for a step that cannot be undone: Cancel is the default and has the focus.
    pub warning: bool,
}

/// The response of the confirming button. Nothing else is a yes.
const CONFIRM: gtk::ResponseType = gtk::ResponseType::Accept;
const CANCEL: gtk::ResponseType = gtk::ResponseType::Cancel;

/// True only for the response of the confirming button.
pub fn is_yes(response: gtk::ResponseType) -> bool {
    response == CONFIRM
}

/// The button that Return, keypad Enter and the space bar press when the dialog opens.
pub fn default_response(warning: bool) -> gtk::ResponseType {
    if warning { CANCEL } else { CONFIRM }
}

/// Opens the dialog and returns at once. `on_end` is called once, with true only when the
/// person pressed the confirming button. Call it on the GTK main thread.
pub fn show(parent: Option<&gtk::Window>, spec: &Spec<'_>, on_end: impl Fn(bool) + 'static) {
    let dialog = gtk::MessageDialog::new(
        parent,
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        if spec.warning {
            gtk::MessageType::Warning
        } else {
            gtk::MessageType::Question
        },
        gtk::ButtonsType::None,
        spec.title,
    );
    dialog.set_secondary_text(Some(spec.body));
    // Shown as text, never as markup: a name with "<" in it stays a name.
    dialog.set_use_markup(false);
    dialog.set_secondary_use_markup(false);
    dialog.set_title("SpiderCleaner");
    dialog.add_button(spec.cancel, CANCEL);
    dialog.add_button(spec.confirm, CONFIRM);
    let default = default_response(spec.warning);
    dialog.set_default_response(default);

    let answered = Cell::new(false);
    dialog.connect_response(move |dialog, response| {
        // Closing the dialog below sends one more response. Only the first one counts.
        if answered.replace(true) {
            return;
        }
        on_end(is_yes(response));
        // After Escape or the close button GTK takes the dialog away itself.
        if response != gtk::ResponseType::DeleteEvent {
            dialog.close();
        }
    });
    dialog.show_all();
    // After it is shown: GTK gives the focus to the first button when the dialog is mapped.
    if let Some(button) = dialog.widget_for_response(default) {
        button.grab_focus();
    }
}

/// A message with one button. Not a question: nothing is decided from it.
pub fn tell(parent: Option<&gtk::Window>, title: &str, body: &str) {
    let dialog = gtk::MessageDialog::new(
        parent,
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Info,
        gtk::ButtonsType::Ok,
        body,
    );
    dialog.set_use_markup(false);
    dialog.set_title(title);
    dialog.connect_response(|dialog, response| {
        if response != gtk::ResponseType::DeleteEvent {
            dialog.close();
        }
    });
    dialog.show_all();
}
