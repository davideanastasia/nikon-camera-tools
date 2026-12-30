// SPDX-License-Identifier: MIT OR Apache-2.0

//! Desktop GUI for the Nikon service toolbox.
//!
//! Layout follows a two-pane design: a fixed sidebar with the connected
//! bodies and a main pane with a header (identity + badges), pill tabs and
//! content cards. Fast operations (device list) run automatically; slow
//! service-mode reads sit behind dedicated buttons and worker tasks.

use std::path::Path;

use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Color, Element, Font, Length, Task, Theme, alignment, color};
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

// --- Palette ----------------------------------------------------------------

mod palette {
    use super::{Color, color};

    /// Window background.
    pub const BACKGROUND: Color = color!(0x0D1117);
    /// Card / panel background.
    pub const PANEL: Color = color!(0x151B23);
    /// Panel border.
    pub const BORDER: Color = color!(0x2A3139);
    /// Elevated surface (hover, selected tabs).
    pub const SURFACE: Color = color!(0x1C2128);
    /// Primary text.
    pub const TEXT: Color = color!(0xE6EDF3);
    /// Muted secondary text.
    pub const MUTED: Color = color!(0x8B949E);
    /// Accent: Nikon yellow, used for primary actions and selection.
    pub const ACCENT: Color = color!(0xFFE100);
    /// Text placed on top of the accent color.
    pub const ON_ACCENT: Color = color!(0x111111);
    /// Positive state (verified / exact match).
    pub const SUCCESS: Color = color!(0x3FB950);
    /// Warning state (pid-only match, warnings).
    pub const WARNING: Color = color!(0xD29922);
    /// Error state.
    pub const DANGER: Color = color!(0xF85149);
    /// Informational accent.
    pub const INFO: Color = color!(0x58A6FF);
}

// --- Model ------------------------------------------------------------------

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

impl BusyKind {
    fn label(&self) -> &'static str {
        match self {
            Self::Refresh => "Refreshing device list…",
            Self::Counters => "Reading counters — the body enters service mode…",
            Self::Dump => "Dumping memory regions…",
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Refresh,
    BodyPicked(u8, u8),
    TabPicked(Tab),
    /// Fast device report finished (identity + profile match).
    Loaded(Result<Vec<String>, String>),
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
    /// USB product id as reported by the location line, e.g. `0x1234`.
    pid: Option<String>,
    model: Option<String>,
    version: Option<String>,
    serial: Option<String>,
    profile_model: Option<String>,
    profile_firmware: Option<String>,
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

    /// Reported model, or a placeholder when the probe found nothing.
    fn name(&self) -> String {
        self.model
            .clone()
            .unwrap_or_else(|| "Unknown body".to_owned())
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

// --- Program ----------------------------------------------------------------

fn load_app() -> Result<App, String> {
    ProfileRegistry::load_dir(Path::new("profiles"))
        .map(App::new)
        .map_err(|error| format!("failed to load profiles: {error}"))
}

/// Runs `command` on a worker thread against a freshly loaded registry and
/// wraps the outcome with `wrap`. Blocking work runs inside `Task::perform`
/// (worker thread), never on the UI thread: USB sessions can stall for
/// seconds and the UI must stay alive.
fn run_task(
    command: Command,
    wrap: impl FnOnce(Result<Vec<String>, String>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            wrap(load_app().and_then(|app| app.execute(command).map_err(|error| error.to_string())))
        },
        |message| message,
    )
}

fn run_info() -> Task<Message> {
    run_task(Command::Info, Message::Loaded)
}

fn run_status(bus: u8, address: u8) -> Task<Message> {
    run_task(
        Command::Status {
            bus: Some(bus),
            device: Some(address),
        },
        move |result| Message::StatusLoaded {
            bus,
            address,
            result,
        },
    )
}

fn run_dump() -> Task<Message> {
    run_task(Command::DumpAll { out: None }, Message::DumpLoaded)
}

fn update(state: &mut State, message: Message) -> Task<Message> {
    match message {
        // Actions are ignored while a worker task is already running.
        Message::Refresh | Message::ReadCounters | Message::DumpAll if state.busy.is_some() => {
            Task::none()
        }
        Message::Refresh => {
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
        Message::BodyPicked(bus, address) => {
            state.selected = Some((bus, address));
            state.status_error = None;
            Task::none()
        }
        Message::TabPicked(tab) => {
            state.tab = tab;
            Task::none()
        }
        Message::ReadCounters => {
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

// --- Parsing ----------------------------------------------------------------

/// Turns a raw line into a labelled `key: value` pair.
fn parse_pair(content: &str) -> Option<(String, String)> {
    let (key, value) = content.split_once(':')?;
    Some((key.trim().to_owned(), value.trim().to_owned()))
}

/// Strips quotes and surrounding whitespace from a reported field value.
fn unquote(value: &str) -> String {
    value.trim().trim_matches('"').to_owned()
}

fn parse_devices(lines: &[String]) -> (Vec<DeviceView>, Vec<String>) {
    let mut devices = Vec::new();
    let mut errors = Vec::new();
    let mut current: Option<DeviceView> = None;

    for line in lines {
        let body = line.trim_start();
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if body.starts_with("failed to load profiles") || body.starts_with("io error") {
            errors.push(body.to_owned());
        } else if body.starts_with("bus ") {
            // Close the previous device block before starting a new one.
            devices.extend(current.take());
            let tokens: Vec<&str> = body.split_whitespace().collect();
            current = Some(DeviceView {
                bus: tokens
                    .get(1)
                    .and_then(|token| token.parse().ok())
                    .unwrap_or(0),
                address: tokens
                    .get(3)
                    .and_then(|token| token.parse().ok())
                    .unwrap_or(0),
                pid: tokens
                    .windows(2)
                    .find(|pair| pair[0] == "pid")
                    .map(|pair| pair[1].to_owned()),
                ..Default::default()
            });
        } else if !indented {
            // Any top-level line ends the device block; only the trailing
            // `profile <model> ... pids [...]` summary lines are not errors.
            devices.extend(current.take());
            if !(body.starts_with("profile ") && body.contains(" pids ")) {
                errors.push(body.to_owned());
            }
        } else if let Some(device) = current.as_mut() {
            if let Some(rest) = body.strip_prefix("device model=") {
                // `device model="M" version="V" serial="S"`
                let mut fields = rest.split(" version=");
                device.model = fields.next().map(unquote);
                let mut fields = fields.next().unwrap_or_default().split(" serial=");
                device.version = fields.next().map(unquote);
                device.serial = fields.next().map(unquote);
            } else if body.starts_with("profile ") {
                // `profile <model> firmware <fw> match <kind> writes_allowed=…`
                let mut tokens = body.split_whitespace();
                device.profile_model = tokens.nth(1).map(str::to_owned);
                device.profile_firmware =
                    tokens
                        .find_map(|token| token.parse::<f32>().ok())
                        .map(|value| {
                            if value.fract() == 0.0 {
                                (value as u32).to_string()
                            } else {
                                value.to_string()
                            }
                        });
                device.match_seen = true;
                device.match_exact = body.contains("match Exact");
            } else if let Some(warning) = body.strip_prefix("warning:") {
                device.warnings.push(warning.trim().to_owned());
            }
        } else {
            errors.push(body.to_owned());
        }
    }
    devices.extend(current.take());
    (devices, errors)
}

/// Counters and stamps parsed from a `status` run.
type ParsedStatus = (Vec<(String, String)>, Vec<(String, String)>);

fn parse_status_lines(lines: &[String]) -> ParsedStatus {
    let (mut counters, mut stamps) = (Vec::new(), Vec::new());
    for line in lines {
        let Some(pair) = parse_pair(line.trim_start()) else {
            continue;
        };
        match pair.0.as_str() {
            "shutter count" | "error events" => counters.push(pair),
            "event stamp" | "timestamp" => stamps.push(pair),
            _ => {}
        }
    }
    (counters, stamps)
}

/// Groups digits of a plain-integer string with `,` separators.
/// Returns the input unchanged when it is not a plain integer.
fn group_digits(value: &str) -> String {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return value.to_owned();
    }
    let len = value.len();
    let mut grouped = String::with_capacity(len + len / 3);
    for (index, digit) in value.char_indices() {
        if index > 0 && (len - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

// --- Styling ----------------------------------------------------------------

fn panel_style(theme: &Theme) -> container::Style {
    let palette = theme.palette();
    container::Style {
        background: Some(palette.background.into()),
        border: iced::Border::default(),
        ..container::Style::default()
    }
}

fn card_style() -> container::Style {
    container::Style {
        background: Some(palette::PANEL.into()),
        border: border(10.0, palette::BORDER),
        ..container::Style::default()
    }
}

fn badge_style(background: Color, foreground: Color) -> container::Style {
    container::Style {
        background: Some(background.scale_alpha(0.18).into()),
        border: border(4.0, background.scale_alpha(0.4)),
        text_color: Some(foreground),
        ..container::Style::default()
    }
}

fn callout_style(color: Color) -> container::Style {
    container::Style {
        background: Some(color.scale_alpha(0.10).into()),
        border: border(6.0, color.scale_alpha(0.45)),
        ..container::Style::default()
    }
}

/// A hairline (1px) rounded border in `color`.
fn border(radius: f32, color: Color) -> iced::Border {
    iced::Border {
        radius: radius.into(),
        width: 1.0,
        color,
    }
}

/// The shared pill shape of every button: 8px radius, hairline border.
fn button_style(
    background: Option<Color>,
    text_color: Color,
    border_color: Color,
) -> button::Style {
    button::Style {
        background: background.map(iced::Background::Color),
        text_color,
        border: border(8.0, border_color),
        ..button::Style::default()
    }
}

fn sidebar_item_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (background, text_color, border_color) = if selected {
            (
                Some(palette::SURFACE),
                palette::TEXT,
                palette::ACCENT.scale_alpha(0.55),
            )
        } else if hovered {
            (
                Some(palette::SURFACE.scale_alpha(0.5)),
                palette::MUTED,
                Color::TRANSPARENT,
            )
        } else {
            (None, palette::MUTED, Color::TRANSPARENT)
        };
        button_style(background, text_color, border_color)
    }
}

fn primary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let accent = palette::ACCENT;
    let (background, text_color) = match status {
        button::Status::Hovered => (accent.scale_alpha(0.85), palette::ON_ACCENT),
        button::Status::Pressed => (accent.scale_alpha(0.7), palette::ON_ACCENT),
        button::Status::Disabled => (accent.scale_alpha(0.25), palette::MUTED),
        button::Status::Active => (accent, palette::ON_ACCENT),
    };
    button_style(Some(background), text_color, Color::TRANSPARENT)
}

fn tab_button_style(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        match (selected, hovered) {
            (true, _) => button_style(
                Some(palette::SURFACE),
                palette::ACCENT,
                palette::ACCENT.scale_alpha(0.55),
            ),
            (false, true) => {
                button_style(Some(palette::SURFACE), palette::TEXT, Color::TRANSPARENT)
            }
            (false, false) => button_style(None, palette::MUTED, Color::TRANSPARENT),
        }
    }
}

// --- Widgets ----------------------------------------------------------------

/// Accent-filled action button; it ignores presses while `enabled` is false.
fn primary_button(
    label: &'static str,
    enabled: bool,
    message: Message,
) -> button::Button<'static, Message> {
    button(text(label).color(palette::ON_ACCENT))
        .padding([8, 16])
        .style(primary_button_style)
        .on_press_maybe(enabled.then_some(message))
}

fn badge(label: &str, background: Color, foreground: Color) -> Element<'static, Message> {
    container(
        text(label.to_owned())
            .size(11)
            .font(Font::MONOSPACE)
            .color(foreground),
    )
    .padding([3, 8])
    .style(move |_| badge_style(background, foreground))
    .into()
}

fn match_badge(device: &DeviceView) -> Element<'static, Message> {
    match (device.match_seen, device.match_exact) {
        (true, true) => badge("PROFILE · EXACT", palette::SUCCESS, palette::SUCCESS),
        (true, false) => badge("PROFILE · PID ONLY", palette::WARNING, palette::WARNING),
        (false, _) => badge("NO PROFILE", palette::MUTED, palette::MUTED),
    }
}

/// A `label ..... value` row with the value right-aligned in monospace.
fn key_value(label: &str, value: &str) -> Element<'static, Message> {
    row![
        text(label.to_owned()).color(palette::MUTED),
        Space::new().width(Length::Fill),
        text(value.to_owned())
            .font(Font::MONOSPACE)
            .color(palette::TEXT),
    ]
    .into()
}

fn card(
    title: &'static str,
    children: Vec<Element<'static, Message>>,
) -> Element<'static, Message> {
    container(
        column![text(title).size(13).color(palette::MUTED)]
            .spacing(8)
            .extend(children),
    )
    .padding(16)
    .style(|_| card_style())
    .into()
}

fn stat_tile(label: &str, value: &str) -> Element<'static, Message> {
    let display = group_digits(value);
    container(
        column![
            text(display)
                .size(30)
                .font(Font::MONOSPACE)
                .color(if value == "unavailable" {
                    palette::MUTED
                } else {
                    palette::ACCENT
                }),
            text(label.to_owned()).size(12).color(palette::MUTED),
        ]
        .spacing(4),
    )
    .padding(16)
    .width(Length::Fill)
    .style(|_| card_style())
    .into()
}

fn callout(message: &str, color: Color) -> Element<'static, Message> {
    container(text(message.to_owned()).size(13).color(color))
        .padding([10, 14])
        .style(move |_| callout_style(color))
        .into()
}

// --- Layout -----------------------------------------------------------------

const SIDEBAR_WIDTH: f32 = 248.0;

fn sidebar(state: &State) -> Element<'_, Message> {
    let logo = row![
        container(text("N").size(15).color(palette::ON_ACCENT))
            .padding([4, 9])
            .style(|_| container::Style {
                background: Some(palette::ACCENT.into()),
                border: border(6.0, Color::TRANSPARENT),
                ..container::Style::default()
            }),
        column![
            text("Nikon Service Tool").size(14),
            text("camera diagnostics").size(11).color(palette::MUTED),
        ]
        .spacing(1),
    ]
    .spacing(10)
    .align_y(iced::Alignment::Center);

    let refreshing = state.busy == Some(BusyKind::Refresh);
    let refresh = primary_button(
        if refreshing {
            "Refreshing…"
        } else {
            "Refresh"
        },
        state.busy.is_none(),
        Message::Refresh,
    )
    .width(Length::Fill);

    let mut bodies = column![text("CONNECTED BODIES").size(10).color(palette::MUTED)].spacing(4);
    if state.devices.is_empty() {
        bodies = bodies.push(
            text(if refreshing {
                "scanning…"
            } else {
                "none found"
            })
            .size(12)
            .color(palette::MUTED),
        );
    }
    for device in &state.devices {
        let selected = state.selected == Some(device.key());
        let subtitle = format!("bus {} · device {}", device.bus, device.address);
        bodies = bodies.push(
            button(
                column![
                    text(device.name()).size(13).color(if selected {
                        palette::TEXT
                    } else {
                        palette::MUTED
                    }),
                    text(subtitle).size(11).color(palette::MUTED),
                ]
                .spacing(2),
            )
            .padding([8, 10])
            .width(Length::Fill)
            .style(sidebar_item_style(selected))
            .on_press(Message::BodyPicked(device.bus, device.address)),
        );
    }

    let footer_text = match &state.busy {
        Some(kind) => kind.label().to_owned(),
        None => "idle".to_owned(),
    };

    container(
        column![
            logo,
            refresh,
            Space::new().height(Length::Fixed(18.0)),
            bodies,
            Space::new().height(Length::Fill),
            text(footer_text).size(11).color(palette::MUTED),
        ]
        .spacing(10)
        .padding(16),
    )
    .width(Length::Fixed(SIDEBAR_WIDTH))
    .height(Length::Fill)
    .style(panel_style)
    .into()
}

fn header(device: &DeviceView) -> Element<'static, Message> {
    // `bus 1 · device 2   ·   pid 0x1234   ·   firmware …   ·   serial …`
    let mut meta = vec![format!("bus {} · device {}", device.bus, device.address)];
    for (label, value) in [
        ("pid", &device.pid),
        ("firmware", &device.version),
        ("serial", &device.serial),
    ] {
        if let Some(value) = value {
            meta.push(format!("{label} {value}"));
        }
    }

    let badges = match &device.version {
        Some(firmware) => row![
            badge(&format!("FW {firmware}"), palette::INFO, palette::INFO),
            match_badge(device)
        ]
        .spacing(6),
        None => row![match_badge(device)].spacing(6),
    };

    container(
        column![
            row![
                text(device.name()).size(26),
                Space::new().width(Length::Fill),
                badges
            ]
            .align_y(iced::Alignment::Center),
            text(meta.join("   ·   ")).size(12).color(palette::MUTED),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .into()
}

fn tabs(state: &State) -> Element<'static, Message> {
    row![
        tab_button(Tab::Identity, "Identity", state.tab),
        tab_button(Tab::Counters, "Counters", state.tab),
        tab_button(Tab::Memory, "Memory", state.tab),
    ]
    .spacing(6)
    .into()
}

fn tab_button(tab: Tab, label: &'static str, selected_tab: Tab) -> Element<'static, Message> {
    button(text(label).size(13))
        .padding([7, 16])
        .style(tab_button_style(tab == selected_tab))
        .on_press(Message::TabPicked(tab))
        .into()
}

fn identity_tab(device: &DeviceView) -> Element<'static, Message> {
    let mut identity_rows = vec![key_value(
        "Bus / device",
        &format!("{} / {}", device.bus, device.address),
    )];
    for (label, value) in [
        ("Model", &device.model),
        ("Firmware", &device.version),
        ("Serial", &device.serial),
        ("USB PID", &device.pid),
        ("Profile", &device.profile_model),
        ("Profile firmware", &device.profile_firmware),
    ] {
        if let Some(value) = value {
            identity_rows.push(key_value(label, value));
        }
    }
    column![card("IDENTITY", identity_rows)]
        .extend(
            device
                .warnings
                .iter()
                .map(|warning| callout(warning, palette::WARNING)),
        )
        .spacing(12)
        .push(Space::new().height(Length::Fill))
        .into()
}

fn counters_tab(state: &State, device: &DeviceView) -> Element<'static, Message> {
    let reading = state.busy == Some(BusyKind::Counters);
    let read = primary_button("Read counters", state.busy.is_none(), Message::ReadCounters);

    let mut content = column![
        row![
            read,
            text(if reading {
                "reading — the body enters service mode…"
            } else if device.counters.is_empty() {
                "not read yet — service-mode EEPROM read"
            } else {
                ""
            })
            .size(12)
            .color(palette::MUTED),
        ]
        .spacing(12)
    ]
    .spacing(12);

    if let Some(error) = &state.status_error {
        content = content.push(callout(error, palette::DANGER));
    }
    if !device.counters.is_empty() {
        let tiles: Vec<Element<'static, Message>> = device
            .counters
            .iter()
            .map(|(label, value)| stat_tile(label, value))
            .collect();
        content = content.push(row(tiles).spacing(10));
    }
    if !device.stamps.is_empty() {
        let stamp_rows: Vec<Element<'static, Message>> = device
            .stamps
            .iter()
            .map(|(label, value)| key_value(label, value))
            .collect();
        content = content.push(card("STAMPS", stamp_rows));
    }

    column![card("DIAGNOSTIC COUNTERS", vec![content.into()])]
        .push(Space::new().height(Length::Fill))
        .into()
}

fn memory_tab(state: &State) -> Element<'static, Message> {
    let dump = primary_button("Dump regions", state.busy.is_none(), Message::DumpAll);

    let log_lines: Vec<Element<'static, Message>> = if state.dump_output.is_empty() {
        vec![
            text(if state.busy == Some(BusyKind::Dump) {
                "dumping…"
            } else {
                "no dump run yet in this session"
            })
            .size(12)
            .color(palette::MUTED)
            .into(),
        ]
    } else {
        state
            .dump_output
            .iter()
            .map(|line| {
                text(line.clone())
                    .size(12)
                    .font(Font::MONOSPACE)
                    .color(palette::TEXT)
                    .into()
            })
            .collect()
    };

    column![card(
        "MEMORY DUMPS",
        vec![
            row![dump].into(),
            scrollable(column(log_lines).spacing(2))
                .height(Length::Fill)
                .into(),
        ],
    )]
    .height(Length::Fill)
    .into()
}

fn empty_main(state: &State) -> Element<'static, Message> {
    let (title, subtitle) = match &state.busy {
        Some(kind) => (kind.label().to_owned(), String::new()),
        None => (
            "No camera selected".to_owned(),
            "Connect a body over USB and press Refresh.".to_owned(),
        ),
    };
    container(
        column![
            text(title).size(20).color(palette::MUTED),
            text(subtitle).size(13).color(palette::MUTED),
        ]
        .spacing(8)
        .align_x(iced::Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(alignment::Horizontal::Center)
    .align_y(alignment::Vertical::Center)
    .into()
}

fn main_pane(state: &State) -> Element<'_, Message> {
    let mut content = column![].spacing(16);

    if let Some(device) = state
        .selected
        .and_then(|key| state.devices.iter().find(|d| d.key() == key))
    {
        content = content.push(header(device));
        content = content.push(tabs(state));
        content = match state.tab {
            Tab::Identity => content.push(identity_tab(device)),
            Tab::Counters => content.push(counters_tab(state, device)),
            Tab::Memory => content.push(memory_tab(state)),
        };
    } else {
        content = content.push(empty_main(state));
    }

    for error in &state.errors {
        content = content.push(callout(error, palette::DANGER));
    }

    container(content)
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view(state: &State) -> Element<'_, Message> {
    row![sidebar(state), main_pane(state)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn theme(_state: &State) -> Theme {
    Theme::custom(
        "Nikon Dark",
        iced::theme::Palette {
            background: palette::BACKGROUND,
            text: palette::TEXT,
            primary: palette::ACCENT,
            success: palette::SUCCESS,
            warning: palette::WARNING,
            danger: palette::DANGER,
        },
    )
}

fn main() -> iced::Result {
    iced::application(|| (State::default(), run_info()), update, view)
        .title("Nikon Service Tool")
        .window_size((1180.0, 760.0))
        .theme(theme)
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_covers_every_command() {
        let commands = App::commands();
        let mut registered: Vec<&Command> = GUI_COMMANDS.iter().collect();
        let mut all: Vec<&Command> = commands.iter().collect();
        registered.sort_by_key(|command| format!("{command:?}"));
        all.sort_by_key(|command| format!("{command:?}"));
        assert_eq!(
            registered, all,
            "GUI_COMMANDS out of sync with nikon_app::Command"
        );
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
        assert_eq!(device.pid.as_deref(), Some("0x1111"));
        assert_eq!(device.model.as_deref(), Some("CAM-A"));
        assert_eq!(device.version.as_deref(), Some("V1.00"));
        assert_eq!(device.serial.as_deref(), Some("7420218"));
        assert_eq!(device.profile_model.as_deref(), Some("CAM-A"));
        assert_eq!(device.profile_firmware.as_deref(), Some("1"));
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

    #[test]
    fn group_digits_inserts_separators() {
        assert_eq!(group_digits("36668"), "36,668");
        assert_eq!(group_digits("10435"), "10,435");
        assert_eq!(group_digits("999"), "999");
        assert_eq!(group_digits("131c0a00"), "131c0a00");
        assert_eq!(group_digits("unavailable"), "unavailable");
    }
}
