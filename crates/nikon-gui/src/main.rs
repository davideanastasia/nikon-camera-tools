// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::Path;

use iced::widget::{button, column, container, pick_list, text};
use iced::{Color, Element, Task};
use nikon_app::{App, Command};
use nikon_models::ProfileRegistry;

/// Every command with a GUI counterpart. The parity test below fails CI
/// if a `nikon_app::Command` variant has no entry here.
#[cfg_attr(not(test), allow(dead_code))]
const GUI_COMMANDS: &[Command] = &[
    Command::Info,
    Command::Status {
        bus: None,
        device: None,
    },
    Command::DumpAll { out: None },
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Identity,
    Counters,
    Memory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BusyKind {
    Refresh,
    Counters,
    Dump,
}

#[derive(Debug, Clone)]
enum Message {
    Refresh,
    BodyPicked(CameraChoice),
    TabPicked(Tab),
    /// Fast device report finished (identity + profile match).
    Loaded(Result<Vec<String>, String>),
    /// Slow per-body status read requested.
    ReadCounters,
    /// Slow per-body status read finished.
    StatusLoaded {
        bus: u8,
        address: u8,
        result: Result<Vec<String>, String>,
    },
    DumpAll,
    /// Slow memory dump finished.
    DumpLoaded(Result<Vec<String>, String>),
}

/// One connected body, parsed from `nikon-app::info` output.
#[derive(Debug, Default, Clone, PartialEq)]
struct DeviceView {
    bus: u8,
    address: u8,
    /// USB location line, e.g. `bus 1 device 1 pid 0x1111`.
    bus_line: String,
    model: Option<String>,
    version: Option<String>,
    serial: Option<String>,
    profile_line: Option<String>,
    match_exact: bool,
    match_seen: bool,
    warnings: Vec<String>,
    counters: Vec<(String, String)>,
    stamps: Vec<(String, String)>,
}

impl DeviceView {
    fn key(&self) -> (u8, u8) {
        (self.bus, self.address)
    }

    /// Picker label: model when known, bus line otherwise.
    fn choice_label(&self) -> String {
        let id = format!("bus {} device {}", self.bus, self.address);
        match &self.model {
            Some(model) => format!("{model} ({id})"),
            None => id,
        }
    }
}

/// Pick-list entry for the camera selector.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CameraChoice {
    bus: u8,
    address: u8,
    label: String,
}

impl std::fmt::Display for CameraChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.label)
    }
}

#[derive(Debug, Default)]
struct State {
    devices: Vec<DeviceView>,
    errors: Vec<String>,
    /// Selected body as (bus, device address); persists across refreshes.
    selected: Option<(u8, u8)>,
    tab: Tab,
    busy: Option<BusyKind>,
    status_error: Option<String>,
    dump_output: Vec<String>,
}

fn load_app() -> Result<App, String> {
    ProfileRegistry::load_dir(Path::new("profiles"))
        .map(App::new)
        .map_err(|error| error.to_string())
}

/// Blocking work runs inside `Task::perform` (worker thread), never on the
/// UI thread: USB sessions can stall for seconds and the UI must stay alive.
fn run_info() -> Task<Message> {
    Task::perform(
        async move {
            match load_app() {
                Ok(app) => Message::Loaded(app.execute(Command::Info).map_err(|e| e.to_string())),
                Err(error) => Message::Loaded(Err(format!("failed to load profiles: {error}"))),
            }
        },
        |message| message,
    )
}

fn run_status(bus: u8, address: u8) -> Task<Message> {
    Task::perform(
        async move {
            match load_app() {
                Ok(app) => Message::StatusLoaded {
                    bus,
                    address,
                    result: app
                        .execute(Command::Status {
                            bus: Some(bus),
                            device: Some(address),
                        })
                        .map_err(|e| e.to_string()),
                },
                Err(error) => Message::StatusLoaded {
                    bus,
                    address,
                    result: Err(format!("failed to load profiles: {error}")),
                },
            }
        },
        |message| message,
    )
}

fn run_dump() -> Task<Message> {
    Task::perform(
        async move {
            match load_app() {
                Ok(app) => Message::DumpLoaded(
                    app.execute(Command::DumpAll { out: None })
                        .map_err(|e| e.to_string()),
                ),
                Err(error) => Message::DumpLoaded(Err(format!("failed to load profiles: {error}"))),
            }
        },
        |message| message,
    )
}

/// Turns a raw `info` line into a labelled `key: value` counter/stamp pair.
fn parse_pair(content: &str) -> Option<(String, String)> {
    let (key, value) = content.split_once(':')?;
    Some((key.trim().to_owned(), value.trim().to_owned()))
}

fn parse_devices(lines: &[String]) -> (Vec<DeviceView>, Vec<String>) {
    let mut devices = Vec::new();
    let mut errors = Vec::new();
    let mut current: Option<DeviceView> = None;

    for line in lines {
        let body = line.trim_start();
        let indented = line.starts_with(' ') || line.starts_with('\t');
        match () {
            _ if body.starts_with("failed to load profiles") || body.starts_with("io error") => {
                errors.push(body.to_owned());
            }
            _ if body.starts_with("bus ") => {
                if let Some(device) = current.take() {
                    devices.push(device);
                }
                let mut device = DeviceView {
                    bus_line: body.to_owned(),
                    ..DeviceView::default()
                };
                // bus_line: `bus <b> device <a> pid 0x…`
                let mut parts = body.split_whitespace();
                device.bus = parts.nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                device.address = parts.nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                current = Some(device);
            }
            // Top-level `profile <model> ... pids [...]` lines end a device block.
            _ if !indented && body.starts_with("profile ") && body.contains(" pids ") => {
                if let Some(device) = current.take() {
                    devices.push(device);
                }
            }
            _ if !indented => {
                if let Some(device) = current.take() {
                    devices.push(device);
                }
                errors.push(body.to_owned());
            }
            _ => {
                let Some(device) = current.as_mut() else {
                    errors.push(body.to_owned());
                    continue;
                };
                if let Some(rest) = body.strip_prefix("device model=") {
                    let mut parts = rest.split(" version=");
                    device.model = parts
                        .next()
                        .map(|value| value.trim().trim_matches('"').to_owned());
                    let tail = parts.next().unwrap_or_default();
                    let mut fields = tail.split(" serial=");
                    device.version = fields
                        .next()
                        .map(|value| value.trim().trim_matches('"').to_owned());
                    device.serial = fields
                        .next()
                        .map(|value| value.trim().trim_matches('"').to_owned());
                } else if body.starts_with("profile ") {
                    device.profile_line = Some(body.to_owned());
                    device.match_seen = true;
                    device.match_exact = body.contains("match Exact");
                } else if body.starts_with("warning:") {
                    device
                        .warnings
                        .push(body.trim_start_matches("warning:").trim().to_owned());
                }
            }
        }
    }
    if let Some(device) = current.take() {
        devices.push(device);
    }
    (devices, errors)
}

/// Counters and stamps parsed from a `status` run.
type ParsedStatus = (Vec<(String, String)>, Vec<(String, String)>);

fn parse_status_lines(lines: &[String]) -> ParsedStatus {
    let mut counters = Vec::new();
    let mut stamps = Vec::new();
    for line in lines {
        let body = line.trim_start();
        if (body.starts_with("shutter count:") || body.starts_with("error events:"))
            && let Some(pair) = parse_pair(body)
        {
            counters.push(pair);
        } else if (body.starts_with("event stamp:") || body.starts_with("timestamp:"))
            && let Some(pair) = parse_pair(body)
        {
            stamps.push(pair);
        }
    }
    (counters, stamps)
}

fn labelled(label: &str, value: &str) -> Element<'static, Message> {
    text(format!("{label}: {value}")).into()
}

fn section(
    title: &'static str,
    children: Vec<Element<'static, Message>>,
) -> Element<'static, Message> {
    let mut section = column![text(title).size(16)].spacing(2);
    for child in children {
        section = section.push(child);
    }
    container(section)
        .padding(8)
        .style(|_| container::Style {
            background: Some(iced::Background::Color(Color::from_rgb(0.14, 0.14, 0.14))),
            border: iced::Border {
                radius: 4.0.into(),
                width: 1.0,
                color: Color::from_rgb(0.35, 0.35, 0.35),
            },
            ..container::Style::default()
        })
        .into()
}

fn identity_section(device: &DeviceView) -> Element<'static, Message> {
    let mut children: Vec<Element<'static, Message>> = vec![text(device.bus_line.clone()).into()];
    if let Some(model) = &device.model {
        children.push(labelled("model", model));
    }
    if let Some(version) = &device.version {
        children.push(labelled("firmware", version));
    }
    if let Some(serial) = &device.serial {
        children.push(labelled("serial", serial));
    }
    let match_line = match (device.match_seen, device.match_exact) {
        (true, true) => Some(labelled("profile match", "Exact")),
        (true, false) => Some(labelled("profile match", "PID only")),
        (false, _) => None,
    };
    if let Some(line) = match_line {
        children.push(line);
    }
    for warning in &device.warnings {
        children.push(
            text(format!("warning: {warning}"))
                .color(Color::from_rgb(0.9, 0.7, 0.2))
                .into(),
        );
    }
    section("Identity", children)
}

fn update(state: &mut State, message: Message) -> Task<Message> {
    match message {
        Message::Refresh => {
            if state.busy.is_some() {
                return Task::none();
            }
            state.busy = Some(BusyKind::Refresh);
            state.errors.clear();
            run_info()
        }
        Message::Loaded(result) => {
            state.busy = None;
            match result {
                Ok(lines) => {
                    let (devices, errors) = parse_devices(&lines);
                    // Keep the selection when the body is still present.
                    let still_present = state
                        .selected
                        .as_ref()
                        .is_some_and(|key| devices.iter().any(|d| d.key() == *key));
                    if !still_present {
                        state.selected = devices.first().map(|device| device.key());
                    }
                    state.devices = devices;
                    state.errors = errors;
                }
                Err(error) => {
                    state.devices.clear();
                    state.errors = vec![error];
                }
            }
            Task::none()
        }
        Message::BodyPicked(choice) => {
            state.selected = Some((choice.bus, choice.address));
            state.status_error = None;
            Task::none()
        }
        Message::TabPicked(tab) => {
            state.tab = tab;
            Task::none()
        }
        Message::ReadCounters => {
            if state.busy.is_some() {
                return Task::none();
            }
            let Some((bus, address)) = state.selected else {
                return Task::none();
            };
            state.busy = Some(BusyKind::Counters);
            state.status_error = None;
            run_status(bus, address)
        }
        Message::StatusLoaded {
            bus,
            address,
            result,
        } => {
            state.busy = None;
            if let Some(device) = state
                .devices
                .iter_mut()
                .find(|device| device.key() == (bus, address))
            {
                match result {
                    Ok(lines) => {
                        let (counters, stamps) = parse_status_lines(&lines);
                        device.counters = counters;
                        device.stamps = stamps;
                    }
                    Err(error) => {
                        state.status_error = Some(error);
                    }
                }
            }
            Task::none()
        }
        Message::DumpAll => {
            if state.busy.is_some() {
                return Task::none();
            }
            state.busy = Some(BusyKind::Dump);
            run_dump()
        }
        Message::DumpLoaded(result) => {
            state.busy = None;
            state.tab = Tab::Memory;
            match result {
                Ok(lines) => state.dump_output = lines,
                Err(error) => state.errors = vec![error],
            }
            Task::none()
        }
    }
}

fn selected_device(state: &State) -> Option<DeviceView> {
    let key = state.selected?;
    state.devices.iter().find(|d| d.key() == key).cloned()
}

fn tabs_row(state: &State) -> Element<'static, Message> {
    let mut row = iced::widget::Row::new().spacing(4);
    for (tab, label) in [
        (Tab::Identity, "Identity"),
        (Tab::Counters, "Counters"),
        (Tab::Memory, "Memory"),
    ] {
        let marker = if state.tab == tab { "▸ " } else { "" };
        row = row.push(button(text(format!("{marker}{label}"))).on_press(Message::TabPicked(tab)));
    }
    row.into()
}

fn counters_tab(state: &State, device: &DeviceView) -> Element<'static, Message> {
    let mut children: Vec<Element<'static, Message>> = vec![
        button("Read counters")
            .on_press(Message::ReadCounters)
            .into(),
    ];
    if state.busy == Some(BusyKind::Counters) {
        children.push(text("Reading counters…").into());
    }
    if let Some(error) = &state.status_error {
        children.push(
            text(error.clone())
                .color(Color::from_rgb(0.9, 0.3, 0.3))
                .into(),
        );
    }
    if device.counters.is_empty() {
        children.push(text("not read yet — press Read counters").into());
    } else {
        for (key, value) in &device.counters {
            children.push(labelled(key, value));
        }
    }
    if !device.stamps.is_empty() {
        for (key, value) in &device.stamps {
            children.push(labelled(key, value));
        }
    }
    section("Diagnostics (slow service-mode reads)", children)
}

fn memory_tab(state: &State, device: &DeviceView) -> Element<'static, Message> {
    let mut children: Vec<Element<'static, Message>> =
        vec![button("Dump regions").on_press(Message::DumpAll).into()];
    if state.busy == Some(BusyKind::Dump) {
        children.push(text("Dumping…").into());
    }
    if state.dump_output.is_empty() {
        children.push(text("no dump run yet in this session").into());
    } else {
        for line in &state.dump_output {
            children.push(text(line.clone()).into());
        }
    }
    let _ = device;
    section("Memory dumps (slow service-mode reads)", children)
}

fn view(state: &State) -> Element<'_, Message> {
    let mut page = column![text("Nikon Service Tool").size(22)].spacing(10);

    // Camera selector row.
    let choices: Vec<CameraChoice> = state
        .devices
        .iter()
        .map(|device| CameraChoice {
            bus: device.bus,
            address: device.address,
            label: device.choice_label(),
        })
        .collect();
    let selected_choice = state.selected.as_ref().and_then(|key| {
        choices
            .iter()
            .find(|choice| (choice.bus, choice.address) == *key)
            .cloned()
    });
    let selector: Element<'static, Message> = if choices.is_empty() {
        text("No bodies detected — press Refresh.").into()
    } else {
        pick_list(choices, selected_choice, Message::BodyPicked).into()
    };
    page = page.push(
        iced::widget::Row::new()
            .spacing(8)
            .push(text("Camera:").size(16))
            .push(selector)
            .push(button("Refresh").on_press(Message::Refresh)),
    );

    if let Some(kind) = &state.busy {
        let label = match kind {
            BusyKind::Refresh => "Refreshing device list…",
            BusyKind::Counters => "Reading counters…",
            BusyKind::Dump => "Dumping memory regions…",
        };
        page = page.push(text(label).color(Color::from_rgb(0.6, 0.8, 1.0)));
    }

    for error in &state.errors {
        page = page.push(text(error.clone()).color(Color::from_rgb(0.9, 0.3, 0.3)));
    }

    if let Some(device) = selected_device(state) {
        page = page.push(tabs_row(state));
        let tab_content = match state.tab {
            Tab::Identity => identity_section(&device),
            Tab::Counters => counters_tab(state, &device),
            Tab::Memory => memory_tab(state, &device),
        };
        page = page.push(tab_content);
    } else if !state.busy.is_some() {
        page = page.push(text("Select a camera above to see its functions."));
    }

    container(page).padding(12).into()
}

fn main() -> iced::Result {
    iced::run(update, view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_covers_every_command() {
        let mut registered: Vec<&Command> = GUI_COMMANDS.iter().collect();
        let mut all = App::commands();
        registered.sort_by_key(|command| format!("{command:?}"));
        all.sort_by_key(|command| format!("{command:?}"));
        assert_eq!(
            registered.len(),
            all.len(),
            "GUI_COMMANDS out of sync with nikon_app::Command"
        );
        for (left, right) in registered.iter().zip(all.iter()) {
            assert_eq!(*left, right);
        }
    }

    fn sample_lines() -> Vec<String> {
        vec![
            "bus 1 device 2 pid 0x1111".to_owned(),
            "  device model=\"CAM-A\" version=\"V1.00\" serial=\"7420218\"".to_owned(),
            "  profile CAM-A firmware 1.00 match PidOnly writes_allowed=false".to_owned(),
            "  warning: reported firmware \"V1.00\" does not match profile firmware \"1.00\""
                .to_owned(),
            "profile CAM-A firmware 1.00 pids [4369]".to_owned(),
            "profile CAM-B firmware 2.00 pids [4394]".to_owned(),
        ]
    }

    #[test]
    fn parse_devices_extracts_bus_address_and_identity() {
        let (devices, errors) = parse_devices(&sample_lines());
        assert_eq!(devices.len(), 1, "devices: {devices:?}");
        assert_eq!(errors.len(), 0, "errors: {errors:?}");
        let device = &devices[0];
        assert_eq!(device.bus, 1);
        assert_eq!(device.address, 2);
        assert_eq!(device.bus_line, "bus 1 device 2 pid 0x1111");
        assert_eq!(device.model.as_deref(), Some("CAM-A"));
        assert_eq!(device.version.as_deref(), Some("V1.00"));
        assert_eq!(device.serial.as_deref(), Some("7420218"));
        assert!(device.match_seen);
        assert!(!device.match_exact);
        assert!(device.counters.is_empty());
        assert!(device.stamps.is_empty());
    }

    #[test]
    fn parse_status_lines_splits_counters_and_stamps() {
        let lines = [
            "shutter count: 36668".to_owned(),
            "error events: 0".to_owned(),
            "event stamp: 00000000".to_owned(),
            "timestamp: 131c0a00".to_owned(),
        ];
        let (counters, stamps) = parse_status_lines(&lines);
        assert_eq!(
            counters,
            [
                ("shutter count".to_owned(), "36668".to_owned()),
                ("error events".to_owned(), "0".to_owned())
            ]
        );
        assert_eq!(
            stamps,
            [
                ("event stamp".to_owned(), "00000000".to_owned()),
                ("timestamp".to_owned(), "131c0a00".to_owned())
            ]
        );
    }

    #[test]
    fn parse_devices_treats_top_level_lines_as_errors() {
        let lines = vec![
            "no profile matches the connected body".to_owned(),
            "bus 1 device 1 pid 0x1111".to_owned(),
        ];
        let (devices, errors) = parse_devices(&lines);
        assert_eq!(devices.len(), 1);
        assert_eq!(errors.len(), 1);
    }
}
