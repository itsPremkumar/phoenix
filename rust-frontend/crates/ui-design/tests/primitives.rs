//! Semantic and snapshot tests for the accessible design primitives.
//!
//! Semantic tests query the `AccessKit` tree that `egui_kittest` exposes, so a
//! primitive that fails to register its role or label fails here. Snapshot
//! tests pin the token-driven painting of the chrome-drawing primitives.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_design::primitives::{
    ButtonKind, ModalResponse, Status, TabItem, Toast, Tone, badge, button, modal, search_field,
    status_dot, tabs, toast, toolbar,
};
use ui_design::tokens::TokenSet;

/// The shipped dark theme every primitive test renders with.
const DARK_THEME: &str = include_str!("../../../config/themes/phoenix-dark.toml");

fn tokens() -> Result<TokenSet, Box<dyn std::error::Error>> {
    Ok(TokenSet::from_toml(DARK_THEME)?)
}

#[test]
fn button_exposes_role_and_label_and_click() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let mut harness = Harness::new_ui_state(
        |ui, clicked: &mut bool| {
            if button(ui, &tokens, "Send", ButtonKind::Primary, true).clicked() {
                *clicked = true;
            }
        },
        false,
    );

    harness.get_by_role_and_label(Role::Button, "Send").click();
    harness.run();

    assert!(*harness.state(), "an enabled button reports its click");
    Ok(())
}

#[test]
fn disabled_button_rejects_click() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let mut harness = Harness::new_ui_state(
        |ui, clicked: &mut bool| {
            if button(ui, &tokens, "Send", ButtonKind::Primary, false).clicked() {
                *clicked = true;
            }
        },
        false,
    );

    harness.get_by_role_and_label(Role::Button, "Send").click();
    harness.run();

    assert!(!*harness.state(), "a disabled button ignores clicks");
    Ok(())
}

#[test]
fn badge_exposes_its_label() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let harness = Harness::new_ui(|ui| {
        let _response = badge(ui, &tokens, "Beta", Tone::Accent);
    });

    let node = harness.get_by_role(Role::Label);
    assert_eq!(node.value().as_deref(), Some("Beta"));
    Ok(())
}

#[test]
fn status_dot_exposes_status_label() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let harness = Harness::new_ui(|ui| {
        let _response = status_dot(ui, &tokens, Status::Online);
    });

    harness.get_by_role_and_label(Role::Status, "Online");
    Ok(())
}

#[test]
fn tabs_expose_tab_roles_and_selection() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let items = [
        TabItem {
            id: "chat".to_owned(),
            label: "Chat".to_owned(),
        },
        TabItem {
            id: "runs".to_owned(),
            label: "Runs".to_owned(),
        },
    ];
    let mut harness = Harness::new_ui_state(
        |ui, selected: &mut usize| {
            let _response = tabs(ui, &tokens, &items, selected);
        },
        0,
    );

    harness.get_by_role(Role::TabList);
    harness.get_by_role_and_label(Role::Tab, "Runs").click();
    harness.run();

    assert_eq!(*harness.state(), 1, "clicking a tab selects its index");
    Ok(())
}

#[test]
fn toolbar_hosts_its_content() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let mut harness = Harness::new_ui_state(
        |ui, clicked: &mut bool| {
            let _response = toolbar(ui, &tokens, |ui| {
                if button(ui, &tokens, "Run", ButtonKind::Primary, true).clicked() {
                    *clicked = true;
                }
            });
        },
        false,
    );

    harness.get_by_role(Role::Toolbar);
    harness.get_by_role_and_label(Role::Button, "Run").click();
    harness.run();

    assert!(*harness.state(), "toolbar content stays interactive");
    Ok(())
}

#[test]
fn search_field_exposes_hint_and_accepts_text() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let mut harness = Harness::new_ui_state(
        |ui, text: &mut String| {
            let _response = search_field(ui, &tokens, text, "Search");
        },
        String::new(),
    );

    harness
        .get_by_role_and_label(Role::SearchInput, "Search")
        .click();
    harness.run();
    harness.get_by_role(Role::SearchInput).type_text("hello");
    harness.run();

    assert_eq!(harness.state().as_str(), "hello");
    Ok(())
}

#[test]
fn modal_exposes_dialog_and_reports_close() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let mut harness = Harness::new_ui_state(
        |ui, last: &mut Option<ModalResponse>| {
            let response = modal(ui, &tokens, "Confirm", |ui| {
                ui.label("Body");
            });
            if response.close_requested || last.is_none() {
                *last = Some(response);
            }
        },
        None,
    );

    harness.get_by_role_and_label(Role::Dialog, "Confirm");
    assert_eq!(
        *harness.state(),
        Some(ModalResponse {
            open: true,
            close_requested: false,
        })
    );

    harness.key_press(egui::Key::Escape);
    harness.run();

    assert_eq!(
        *harness.state(),
        Some(ModalResponse {
            open: false,
            close_requested: true,
        }),
        "escape requests the modal to close"
    );
    Ok(())
}

#[test]
fn toast_exposes_alert_message() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let notice = Toast {
        message: "Saved".to_owned(),
        tone: Tone::Success,
    };
    let harness = Harness::new_ui(|ui| {
        let _response = toast(ui, &tokens, &notice);
    });

    harness.get_by_role_and_label(Role::Alert, "Saved");
    Ok(())
}

#[test]
fn primary_button_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let mut harness = Harness::builder().with_fit_contents().build_ui(|ui| {
        let _response = button(ui, &tokens, "Send", ButtonKind::Primary, true);
    });

    harness
        .try_snapshot("primary_button")
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(())
}

#[test]
fn badge_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let mut harness = Harness::builder().with_fit_contents().build_ui(|ui| {
        let _response = badge(ui, &tokens, "Beta", Tone::Success);
    });

    harness
        .try_snapshot("badge")
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(())
}

#[test]
fn tabs_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let items = [
        TabItem {
            id: "chat".to_owned(),
            label: "Chat".to_owned(),
        },
        TabItem {
            id: "runs".to_owned(),
            label: "Runs".to_owned(),
        },
    ];
    let mut selected = 1;
    let mut harness = Harness::builder().with_fit_contents().build_ui(|ui| {
        let _response = tabs(ui, &tokens, &items, &mut selected);
    });

    harness
        .try_snapshot("tabs")
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(())
}

#[test]
fn toast_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = tokens()?;
    let notice = Toast {
        message: "Saved".to_owned(),
        tone: Tone::Success,
    };
    let mut harness = Harness::builder().with_fit_contents().build_ui(|ui| {
        let _response = toast(ui, &tokens, &notice);
    });

    harness
        .try_snapshot("toast")
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(())
}
