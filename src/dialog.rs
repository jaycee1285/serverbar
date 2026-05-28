use crate::config::ProcessConfig;
use gtk::prelude::*;
use gtk::{Align, ApplicationWindow, Box as GtkBox, Button, Entry, Label, Orientation, SpinButton};

/// Open the "Add Process" form. `on_save` is invoked with a validated
/// `ProcessConfig` when the user clicks Save; the window closes either way.
pub fn open<F>(app: &gtk::Application, on_save: F)
where
    F: Fn(ProcessConfig) + 'static,
{
    let win = ApplicationWindow::builder()
        .application(app)
        .title("Add Process")
        .default_width(440)
        .modal(true)
        .resizable(false)
        .build();

    let root = GtkBox::new(Orientation::Vertical, 12);
    root.set_margin_top(16);
    root.set_margin_bottom(16);
    root.set_margin_start(16);
    root.set_margin_end(16);

    let nickname_entry = Entry::builder().placeholder_text("openswarm").build();
    let launch_entry = Entry::builder()
        .placeholder_text("openswarm --supervisor")
        .build();
    let status_entry = Entry::builder()
        .placeholder_text("openswarm status")
        .build();
    let interval_spin = SpinButton::with_range(1.0, 1440.0, 1.0);
    interval_spin.set_value(5.0);

    let error_label = Label::builder()
        .label("")
        .halign(Align::Start)
        .css_classes(vec!["error".to_string()])
        .visible(false)
        .build();

    root.append(&form_row("Nickname", &nickname_entry));
    root.append(&form_row("Launch command", &launch_entry));
    root.append(&form_row("Status command (optional)", &status_entry));
    root.append(&form_row("Poll interval (minutes)", &interval_spin));
    root.append(&error_label);

    let buttons = GtkBox::new(Orientation::Horizontal, 8);
    buttons.set_halign(Align::End);
    let cancel_btn = Button::with_label("Cancel");
    let save_btn = Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    buttons.append(&cancel_btn);
    buttons.append(&save_btn);
    root.append(&buttons);

    win.set_child(Some(&root));

    let win_cancel = win.clone();
    cancel_btn.connect_clicked(move |_| win_cancel.close());

    let win_save = win.clone();
    let nick_e = nickname_entry.clone();
    let launch_e = launch_entry.clone();
    let status_e = status_entry.clone();
    let int_s = interval_spin.clone();
    let err_l = error_label.clone();
    save_btn.connect_clicked(move |_| {
        let nickname = nick_e.text().trim().to_string();
        let launch_command = launch_e.text().trim().to_string();
        if nickname.is_empty() {
            err_l.set_text("Nickname is required.");
            err_l.set_visible(true);
            return;
        }
        if launch_command.is_empty() {
            err_l.set_text("Launch command is required.");
            err_l.set_visible(true);
            return;
        }
        let cfg = ProcessConfig {
            nickname,
            unit_name: None,
            launch_command,
            status_command: status_e.text().trim().to_string(),
            poll_minutes: int_s.value() as u32,
        };
        on_save(cfg);
        win_save.close();
    });

    win.present();
}

fn form_row(label: &str, child: &impl IsA<gtk::Widget>) -> GtkBox {
    let row = GtkBox::new(Orientation::Vertical, 4);
    let lbl = Label::builder().label(label).halign(Align::Start).build();
    row.append(&lbl);
    row.append(child);
    row
}
