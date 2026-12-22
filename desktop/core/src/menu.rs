use crate::local::paths::ServerPlatform;
use crate::product::ProductProfile;
use serde_json::Value;

pub const MENU_ID_QUIT: &str = "quit";
pub const MENU_ID_CHANGE_SERVER: &str = "change-server";
pub const MENU_ID_LOCAL_SERVER: &str = "local-server";
pub const MENU_ID_RELOAD: &str = "reload";
pub const MENU_ID_FORCE_RELOAD: &str = "force-reload";
pub const MENU_ID_ZOOM_RESET: &str = "zoom-reset";
pub const MENU_ID_ZOOM_IN: &str = "zoom-in";
pub const MENU_ID_ZOOM_OUT: &str = "zoom-out";
pub const MENU_ID_FULLSCREEN: &str = "fullscreen";
pub const MENU_ID_TOGGLE_DEVELOPER_TOOLS: &str = "toggle-developer-tools";
pub const MENU_ID_MINIMIZE: &str = "minimize";
pub const MENU_ID_CLOSE: &str = "close";

const LABEL_CHANGE_SERVER: &str = "Change server…";
const LABEL_LOCAL_SERVER: &str = "Local server…";
const LABEL_TOGGLE_DEVELOPER_TOOLS: &str = "Toggle Developer Tools";

pub const ZOOM_MIN: f64 = 0.25;
pub const ZOOM_MAX: f64 = 5.0;
pub const ZOOM_STEP: f64 = 0.1;

#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Submenu {
        label: String,
        items: Vec<MenuEntry>,
    },
    Role(&'static str),
    Item {
        id: &'static str,
        label: &'static str,
    },
    Separator,
}

pub fn build_menu_model(profile: &ProductProfile, platform: ServerPlatform) -> Vec<MenuEntry> {
    let mut items = Vec::new();
    if platform == ServerPlatform::Macos {
        items.push(MenuEntry::Submenu {
            label: profile.product_name.clone(),
            items: vec![
                MenuEntry::Role("about"),
                MenuEntry::Separator,
                MenuEntry::Role("services"),
                MenuEntry::Separator,
                MenuEntry::Role("hide"),
                MenuEntry::Role("hideOthers"),
                MenuEntry::Role("showAll"),
                MenuEntry::Separator,
                MenuEntry::Role("quit"),
            ],
        });
    } else {
        items.push(MenuEntry::Submenu {
            label: "File".to_string(),
            items: vec![MenuEntry::Role("quit")],
        });
    }
    items.push(MenuEntry::Submenu {
        label: "Edit".to_string(),
        items: vec![
            MenuEntry::Role("undo"),
            MenuEntry::Role("redo"),
            MenuEntry::Separator,
            MenuEntry::Role("cut"),
            MenuEntry::Role("copy"),
            MenuEntry::Role("paste"),
            MenuEntry::Role("selectAll"),
        ],
    });
    if profile.server.is_prompt() {
        let mut server_items = vec![MenuEntry::Item {
            id: MENU_ID_CHANGE_SERVER,
            label: LABEL_CHANGE_SERVER,
        }];
        if profile.server.local_enabled() {
            server_items.push(MenuEntry::Item {
                id: MENU_ID_LOCAL_SERVER,
                label: LABEL_LOCAL_SERVER,
            });
        }
        items.push(MenuEntry::Submenu {
            label: "Server".to_string(),
            items: server_items,
        });
    }
    items.push(MenuEntry::Submenu {
        label: "View".to_string(),
        items: vec![
            MenuEntry::Item {
                id: MENU_ID_RELOAD,
                label: "Reload",
            },
            MenuEntry::Item {
                id: MENU_ID_FORCE_RELOAD,
                label: "Force Reload",
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                id: MENU_ID_ZOOM_RESET,
                label: "Actual Size",
            },
            MenuEntry::Item {
                id: MENU_ID_ZOOM_IN,
                label: "Zoom In",
            },
            MenuEntry::Item {
                id: MENU_ID_ZOOM_OUT,
                label: "Zoom Out",
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                id: MENU_ID_FULLSCREEN,
                label: "Toggle Full Screen",
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                id: MENU_ID_TOGGLE_DEVELOPER_TOOLS,
                label: LABEL_TOGGLE_DEVELOPER_TOOLS,
            },
        ],
    });
    items.push(MenuEntry::Submenu {
        label: "Window".to_string(),
        items: vec![MenuEntry::Role("minimize"), MenuEntry::Role("close")],
    });
    items
}

pub fn accelerator_for(id: &str) -> Option<&'static str> {
    match id {
        MENU_ID_RELOAD => Some("CmdOrCtrl+R"),
        MENU_ID_FORCE_RELOAD => Some("CmdOrCtrl+Shift+R"),
        MENU_ID_ZOOM_RESET => Some("CmdOrCtrl+0"),
        MENU_ID_ZOOM_IN => Some("CmdOrCtrl+Plus"),
        MENU_ID_ZOOM_OUT => Some("CmdOrCtrl+Minus"),
        MENU_ID_FULLSCREEN => Some("F11"),
        MENU_ID_QUIT => Some("CmdOrCtrl+Q"),
        MENU_ID_MINIMIZE => Some("CmdOrCtrl+M"),
        MENU_ID_CLOSE => Some("CmdOrCtrl+W"),
        _ => None,
    }
}

pub fn accelerator_for_platform(platform: ServerPlatform, id: &str) -> Option<String> {
    let accelerator = accelerator_for(id)?;
    let modifier = match platform {
        ServerPlatform::Macos => "Cmd",
        ServerPlatform::Windows => "Ctrl",
        ServerPlatform::Linux => "Ctrl",
    };
    Some(accelerator.replace("CmdOrCtrl", modifier))
}

pub fn edit_shortcut_roles() -> [(&'static str, &'static str); 6] {
    [
        ("undo", "CmdOrCtrl+Z"),
        ("redo", "CmdOrCtrl+Shift+Z"),
        ("cut", "CmdOrCtrl+X"),
        ("copy", "CmdOrCtrl+C"),
        ("paste", "CmdOrCtrl+V"),
        ("selectAll", "CmdOrCtrl+A"),
    ]
}

pub fn edit_shortcut_plan(platform: ServerPlatform) -> Vec<(&'static str, String)> {
    edit_shortcut_roles()
        .into_iter()
        .map(|(role, accelerator)| {
            let rendered = match platform {
                ServerPlatform::Macos => accelerator.replace("CmdOrCtrl", "Cmd"),
                ServerPlatform::Windows | ServerPlatform::Linux => {
                    accelerator.replace("CmdOrCtrl", "Ctrl")
                }
            };
            (role, rendered)
        })
        .collect()
}

pub fn describe_menu_model(profile: &ProductProfile, platform: ServerPlatform) -> Value {
    fn collect(items: &[MenuEntry], labels: &mut Vec<String>, ids: &mut Vec<String>) {
        for entry in items {
            match entry {
                MenuEntry::Submenu { label, items } => {
                    labels.push(label.clone());
                    collect(items, labels, ids);
                }
                MenuEntry::Role(role) => labels.push((*role).to_string()),
                MenuEntry::Item { id, label } => {
                    labels.push((*label).to_string());
                    ids.push((*id).to_string());
                }
                MenuEntry::Separator => {}
            }
        }
    }
    let model = build_menu_model(profile, platform);
    let mut top_level: Vec<String> = Vec::new();
    for entry in &model {
        if let MenuEntry::Submenu { label, .. } = entry {
            top_level.push(label.clone());
        }
    }
    let mut labels: Vec<String> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    collect(&model, &mut labels, &mut ids);
    serde_json::json!({
        "topLevel": top_level,
        "labels": labels,
        "ids": ids,
    })
}
