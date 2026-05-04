use crate::process::ProcessStatus;
use ksni::menu::{StandardItem, SubMenu};
use ksni::{MenuItem, Tray};
use tracing::{debug, info};

#[derive(Debug, Clone)]
pub enum TrayEvent {
    AddProcess,
    Start(String),
    Stop(String),
    Refresh,
    Quit,
}

pub struct ServerbarTray {
    pub processes: Vec<(String, ProcessStatus)>,
    pub events: async_channel::Sender<TrayEvent>,
    /// Bumped on every snapshot push. Used by `menu()` to vary the structure
    /// of a hidden submenu so ksni's diff loop sees `*old_childs != new_childs`
    /// and emits `DbusmenuLayoutUpdated` rather than only
    /// `DbusmenuItemsPropertiesUpdated` — the former is honored more reliably
    /// across SNI hosts and forces a full re-fetch of the menu layout.
    pub tick: u64,
}

impl ServerbarTray {
    fn running_count(&self) -> usize {
        self.processes
            .iter()
            .filter(|(_, s)| matches!(s, ProcessStatus::Running))
            .count()
    }
}

impl Tray for ServerbarTray {
    fn id(&self) -> String {
        "com.johncurran.Serverbar".into()
    }

    /// Live count. Hosts that honor `NewTitle` (most do, including patched
    /// ferritebar) use this for the icon's hover tooltip.
    fn title(&self) -> String {
        let running = self.running_count();
        let total = self.processes.len();
        if total == 0 {
            "Serverbar — no processes".into()
        } else {
            format!("Serverbar — {}/{} running", running, total)
        }
    }

    /// Static. The icon doesn't change with state — the menu carries that.
    /// `applications-system` is a freedesktop standard icon that resolves in
    /// Adwaita and most other themes.
    fn icon_name(&self) -> String {
        "applications-system".into()
    }

    /// Live per-process listing. Hosts that honor `NewToolTip` show this
    /// when the tray icon is hovered.
    fn tool_tip(&self) -> ksni::ToolTip {
        let running = self.running_count();
        let total = self.processes.len();
        let title = if total == 0 {
            "Serverbar — no processes".into()
        } else {
            format!("Serverbar — {}/{} running", running, total)
        };
        let description = self
            .processes
            .iter()
            .map(|(name, st)| {
                let tag = match st {
                    ProcessStatus::Running => "[ON] ",
                    ProcessStatus::Stopped => "[OFF]",
                    ProcessStatus::Unknown => "[ ? ]",
                };
                format!("{}  {}", tag, name)
            })
            .collect::<Vec<_>>()
            .join("\n");
        ksni::ToolTip {
            icon_name: String::new(),
            icon_pixmap: vec![],
            title,
            description,
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        debug!(
            count = self.processes.len(),
            running = self.running_count(),
            tick = self.tick,
            "rebuilding tray menu"
        );

        let mut items: Vec<MenuItem<Self>> = Vec::new();

        // Header — count of running processes. Refreshed reliably because the
        // hidden tick submenu (below) forces ksni's LayoutUpdated path on
        // every snapshot.
        let header = if self.processes.is_empty() {
            "Serverbar — no processes".to_string()
        } else {
            format!(
                "Serverbar — {}/{} running",
                self.running_count(),
                self.processes.len()
            )
        };
        items.push(
            StandardItem {
                label: header,
                enabled: false,
                ..Default::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);

        // Per-process rows.
        for (nickname, status) in &self.processes {
            let running = matches!(status, ProcessStatus::Running);
            let tag = match status {
                ProcessStatus::Running => "[ON] ",
                ProcessStatus::Stopped => "[OFF]",
                ProcessStatus::Unknown => "[ ? ]",
            };
            let toggle_icon = if running {
                "media-playback-stop"
            } else {
                "media-playback-start"
            };
            let nick = nickname.clone();

            items.push(
                StandardItem {
                    label: format!("{}  {}", tag, nickname),
                    icon_name: toggle_icon.into(),
                    activate: Box::new(move |t: &mut Self| {
                        let evt = if running {
                            TrayEvent::Stop(nick.clone())
                        } else {
                            TrayEvent::Start(nick.clone())
                        };
                        info!(?evt, "tray click");
                        let _ = t.events.try_send(evt);
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }

        if !self.processes.is_empty() {
            items.push(MenuItem::Separator);
        }

        items.push(
            StandardItem {
                label: "Refresh".into(),
                icon_name: "view-refresh".into(),
                activate: Box::new(|t: &mut Self| {
                    info!("tray click: refresh");
                    let _ = t.events.try_send(TrayEvent::Refresh);
                }),
                ..Default::default()
            }
            .into(),
        );

        items.push(
            StandardItem {
                label: "Add Process…".into(),
                icon_name: "list-add".into(),
                activate: Box::new(|t: &mut Self| {
                    info!("tray click: add");
                    let _ = t.events.try_send(TrayEvent::AddProcess);
                }),
                ..Default::default()
            }
            .into(),
        );

        items.push(
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|t: &mut Self| {
                    info!("tray click: quit");
                    let _ = t.events.try_send(TrayEvent::Quit);
                }),
                ..Default::default()
            }
            .into(),
        );

        // Hidden tick submenu — varies child count per `self.tick` so ksni
        // detects a per-node submenu_children diff and emits LayoutUpdated.
        // Hosts that honor visible=false won't render this; those that don't
        // will see an empty submenu marker, which is acceptable.
        let nested_count = ((self.tick % 3) as usize) + 1;
        let nested: Vec<MenuItem<Self>> = (0..nested_count)
            .map(|i| {
                StandardItem {
                    label: format!("__sb_tick_{i}__"),
                    visible: false,
                    enabled: false,
                    ..Default::default()
                }
                .into()
            })
            .collect();
        items.push(
            SubMenu {
                label: String::new(),
                visible: false,
                submenu: nested,
                ..Default::default()
            }
            .into(),
        );

        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_tray(processes: Vec<(String, ProcessStatus)>) -> ServerbarTray {
        let (tx, _rx) = async_channel::unbounded();
        ServerbarTray {
            processes,
            events: tx,
            tick: 0,
        }
    }

    #[test]
    fn running_count_filters_correctly() {
        let tray = make_tray(vec![
            ("a".into(), ProcessStatus::Running),
            ("b".into(), ProcessStatus::Stopped),
            ("c".into(), ProcessStatus::Running),
            ("d".into(), ProcessStatus::Unknown),
        ]);
        assert_eq!(tray.running_count(), 2);
    }

    #[test]
    fn icon_is_static() {
        // Icon is intentionally constant — the menu carries dynamic state.
        let busy = make_tray(vec![("a".into(), ProcessStatus::Running)]);
        let idle = make_tray(vec![("a".into(), ProcessStatus::Stopped)]);
        let empty = make_tray(vec![]);
        assert_eq!(busy.icon_name(), "applications-system");
        assert_eq!(idle.icon_name(), "applications-system");
        assert_eq!(empty.icon_name(), "applications-system");
    }

    #[test]
    fn title_reflects_running_count() {
        let tray = make_tray(vec![
            ("openswarm".into(), ProcessStatus::Running),
            ("ping".into(), ProcessStatus::Stopped),
        ]);
        assert!(
            tray.title().contains("1/2 running"),
            "got: {:?}",
            tray.title()
        );
    }

    #[test]
    fn tooltip_describes_each_process() {
        let tray = make_tray(vec![
            ("alpha".into(), ProcessStatus::Running),
            ("beta".into(), ProcessStatus::Stopped),
        ]);
        let tt = tray.tool_tip();
        assert!(tt.title.contains("1/2 running"), "title: {:?}", tt.title);
        assert!(tt.description.contains("[ON]"));
        assert!(tt.description.contains("alpha"));
        assert!(tt.description.contains("[OFF]"));
        assert!(tt.description.contains("beta"));
    }

    /// Header reflects state, since the menu is the live channel.
    #[test]
    fn menu_header_reflects_running_count() {
        let tray = make_tray(vec![
            ("openswarm".into(), ProcessStatus::Running),
            ("ping".into(), ProcessStatus::Stopped),
        ]);
        let m = tray.menu();
        // First item is the disabled header.
        if let Some(MenuItem::Standard(item)) = m.first() {
            assert!(
                item.label.contains("1/2 running"),
                "expected '1/2 running' in header, got: {:?}",
                item.label
            );
        } else {
            panic!("first menu item should be the header StandardItem");
        }
    }

    /// The hidden tick submenu must vary child count across consecutive ticks
    /// so ksni's diff loop sees `*old_childs != new_childs`. Verify by
    /// rendering the menu twice with different ticks and confirming the
    /// flattened child counts differ at least once across a 3-tick cycle.
    #[test]
    fn tick_submenu_varies_child_count() {
        let mut child_counts = Vec::new();
        for tick in 0..3 {
            let mut tray = make_tray(vec![("a".into(), ProcessStatus::Running)]);
            tray.tick = tick;
            let m = tray.menu();
            // Last item is the hidden tick submenu.
            if let Some(MenuItem::SubMenu(sm)) = m.last() {
                child_counts.push(sm.submenu.len());
            } else {
                panic!("last item not a SubMenu");
            }
        }
        // Counts should be 1, 2, 3 across ticks 0/1/2.
        assert_eq!(child_counts, vec![1, 2, 3], "got: {child_counts:?}");
    }
}
