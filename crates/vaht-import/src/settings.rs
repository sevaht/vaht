//! Converting Fluxbox's `init` to `settings.toml` (02 §3).
//!
//! Each resource vaht has a setting for becomes that setting, written only
//! when it differs from vaht's default: the built-in `settings.toml` is read
//! for the defaults, so they are written down in one place. What is an interface
//! setting goes into one interface variant, `fluxbox` (02 §10.3). Every other
//! resource is reported: dropped (tabs, the slit, X11 tuning) or not in vaht
//! yet.

mod toolbar_button;

use toml_edit::{Array, DocumentMut, Item, Table, Value};
use vaht_compositor::Config;
use vaht_ipc::{Interface, InterfaceVariants, interface};

use crate::command::{FluxboxCommand, Untranslated};
use crate::outputs::OutputResources;
use crate::pattern::ClientPattern;
use crate::report::{Reason, Report};
use crate::resources::Resources;

/// The prefix of the resources of Fluxbox's first (and, on Wayland, only)
/// screen.
const SCREEN: &str = "session.screen0.";

/// Resource name fragments vaht deliberately drops, and why.
const DROPPED: [(&str, &str); 14] = [
    ("tabs.", "tabs are gone"),
    ("tab.", "tabs are gone"),
    ("tabFocusModel", "tabs are gone"),
    ("tabsAttachArea", "tabs are gone"),
    ("tabPadding", "tabs are gone"),
    ("slit", "the slit is gone"),
    ("colorsPerChannel", "no effect on Wayland"),
    ("cacheMax", "no effect on Wayland"),
    ("cacheLife", "no effect on Wayland"),
    ("configVersion", "no effect on Wayland"),
    ("forcePseudoTransparency", "no effect on Wayland"),
    ("ignoreBorder", "the border always moves the window"),
    ("File", "vaht's file names are fixed"),
    (
        "styleOverlay",
        "styles cannot set the wallpaper, so overlays are not needed",
    ),
];

/// The interface variant that says what Fluxbox's frames, toolbar and menus
/// show.
const INTERFACE_VARIANT: &str = "fluxbox";

/// Returns `value` as plain data, which the interface settings are compared as;
/// none if it is no word, number, flag or list of them.
fn plain_data(value: &Value) -> Option<serde_json::Value> {
    match value {
        Value::String(text) => Some(text.value().as_str().into()),
        Value::Integer(number) => Some((*number.value()).into()),
        Value::Boolean(flag) => Some((*flag.value()).into()),
        Value::Array(items) => items.iter().map(plain_data).collect(),
        Value::Float(_) | Value::Datetime(_) | Value::InlineTable(_) => None,
    }
}

/// The parts of a frame Fluxbox's `defaultDeco` keeps, which vaht can draw.
///
/// It is a preset name or a mask of `DECORM_*` bits
/// (`WindowState::getDecoMaskFromString`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Decoration {
    /// Whether frames have a titlebar.
    has_titlebar: bool,
    /// Whether frames have a handle.
    has_handle: bool,
}

impl Decoration {
    /// Fluxbox's `DECORM_TITLEBAR` bit.
    const TITLEBAR_BIT: i64 = 1 << 0;
    /// Fluxbox's `DECORM_HANDLE` bit.
    const HANDLE_BIT: i64 = 1 << 1;

    /// Reads a preset (`NORMAL`, `TINY`…) or a mask: decimal, `0x` hex or
    /// `0` octal, as `strtol` reads it.
    fn parse(text: &str) -> Option<Self> {
        let preset = |has_titlebar, has_handle| {
            Some(Self {
                has_titlebar,
                has_handle,
            })
        };
        match text.to_ascii_uppercase().as_str() {
            "NORMAL" | "FULL" => preset(true, true),
            "TINY" | "TOOL" => preset(true, false),
            "NONE" | "BORDER" | "TAB" => preset(false, false),
            _ => {
                let (digits, radix) = if let Some(hex) =
                    text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
                {
                    (hex, 16)
                } else if text.len() > 1
                    && let Some(octal) = text.strip_prefix('0')
                {
                    (octal, 8)
                } else {
                    (text, 10)
                };
                let mask = i64::from_str_radix(digits, radix).ok()?;
                preset(mask & Self::TITLEBAR_BIT != 0, mask & Self::HANDLE_BIT != 0)
            }
        }
    }
}

/// What an `init` file becomes: `settings.toml`, `outputs.toml` if it
/// sets any output up, and `bindings.toml`'s `[switches]` if it binds
/// switches.
#[derive(Debug)]
pub(crate) struct InitConversion {
    /// `settings.toml`.
    pub(crate) settings: DocumentMut,
    /// `outputs.toml`.
    pub(crate) outputs: Option<DocumentMut>,
    /// The vaht style's `alpha`s `init` sets, below fully opaque.
    ///
    /// Each is the vaht style element's path (`taskbar`, `menu.frame`), the
    /// alpha, and the line it came from. Fluxbox keeps them in `init`, vaht in
    /// the style.
    pub(crate) alphas: Vec<(&'static str, i64, usize)>,
    /// `bindings.toml`'s `[switches]`, with the line of `init` each came
    /// from.
    pub(crate) switches: Vec<(&'static str, Value, usize)>,
}

/// An `init` file being converted.
#[derive(Debug)]
pub(crate) struct InitFile {
    /// The X resources the init file names, read from the file it points to.
    resources: Resources,
    /// The settings converted so far.
    document: DocumentMut,
    /// vaht's built-in settings, which converted values are compared to.
    defaults: DocumentMut,
}

impl InitFile {
    /// Converts `resources`.
    pub(crate) fn new(resources: Resources) -> Self {
        let settings = Config::FILES
            .iter()
            .find(|file| file.name == "settings.toml")
            .expect("settings.toml is one of vaht's files");
        Self {
            resources,
            document: DocumentMut::new(),
            defaults: settings
                .defaults
                .parse()
                .expect("vaht's built-in settings are valid TOML"),
        }
    }

    /// Converts the resources, noting in `report` what it leaves out.
    pub(crate) fn convert(mut self, report: &mut Report) -> InitConversion {
        let outputs = OutputResources::convert(&mut self.resources, report);
        crate::input::convert(&mut self.resources, &mut self.document, report);
        let switches = self.convert_switches(report);
        self.convert_taskbar_output(&outputs, report);
        self.convert_x_resources();
        self.convert_focus(report);
        self.convert_placement(report);
        self.convert_windows(report);
        self.convert_workspaces();
        self.convert_workspace_wallpapers(report);
        self.convert_taskbar(report);
        if let Some(delay) = self.number(&format!("{SCREEN}menuDelay")) {
            self.set(&["menus", "submenu_delay_milliseconds"], Value::from(delay));
        }
        if let Some(search) = self.resources.claim("session.menuSearch").cloned() {
            let vaht = match search.value.to_ascii_lowercase().as_str() {
                "nowhere" => Some("off"),
                "itemstart" => Some("item-start"),
                "somewhere" => Some("anywhere"),
                _ => None,
            };
            match vaht {
                Some(vaht) => self.set(&["menus", "search"], Value::from(vaht)),
                None => self.note(
                    report,
                    search.line,
                    format!("the menu search {}", search.value),
                ),
            }
        }
        self.convert_activation_environment(report);
        self.convert_input_emulation(report);
        self.accept_what_vaht_does();
        self.report_unused(report);
        let alphas = self.style_alphas();
        InitConversion {
            settings: self.document,
            outputs: outputs.document(),
            alphas,
            switches,
        }
    }

    /// Returns the toolbar's and the menus' alpha, those below fully
    /// opaque, as the vaht style elements vaht keeps them in.
    fn style_alphas(&mut self) -> Vec<(&'static str, i64, usize)> {
        [("toolbar.alpha", "taskbar"), ("menu.alpha", "menu.frame")]
            .into_iter()
            .filter_map(|(name, element)| {
                let resource = self.resources.claim(&format!("{SCREEN}{name}"))?.clone();
                let alpha: i64 = resource.value.parse().ok()?;
                (alpha < 255).then(|| (element, alpha.clamp(0, 255), resource.line))
            })
            .collect()
    }

    /// Which X programs may emulate input.
    ///
    /// That is `session.xwayland.inputEmulation` (`ask`, `allow`, `deny`) and
    /// its `.allow` and `.deny` lists (names split by spaces or commas).
    fn convert_input_emulation(&mut self, report: &mut Report) {
        const PREFIX: &str = "session.xwayland.inputEmulation";
        if let Some(resource) = self.resources.claim(PREFIX).cloned() {
            let value = resource.value.to_ascii_lowercase();
            match value.as_str() {
                "ask" | "allow" | "deny" => self.set(
                    &["xwayland", "input_emulation", "default"],
                    Value::from(value.as_str()),
                ),
                _ => self.note(
                    report,
                    resource.line,
                    format!("{PREFIX} = {}", resource.value),
                ),
            }
        }
        for list in ["allow", "deny"] {
            let Some(names) = self.resources.value(&format!("{PREFIX}.{list}")) else {
                continue;
            };
            let names: Array = names
                .split(|character: char| character == ',' || character.is_whitespace())
                .filter(|name| !name.is_empty())
                .collect();
            self.set(&["xwayland", "input_emulation", list], Value::Array(names));
        }
    }

    /// When the activation environment is updated:
    /// `session.updateActivationEnvironment` (`auto`, or a yes or no).
    fn convert_activation_environment(&mut self, report: &mut Report) {
        let Some(resource) = self
            .resources
            .claim("session.updateActivationEnvironment")
            .cloned()
        else {
            return;
        };
        let value = resource.value.to_ascii_lowercase();
        let vaht = match value.as_str() {
            "auto" => Some("auto"),
            "true" | "yes" | "1" => Some("always"),
            "false" | "no" | "0" => Some("never"),
            _ => None,
        };
        match vaht {
            Some(vaht) => self.set(
                &["session", "update_activation_environment"],
                Value::from(vaht),
            ),
            None => self.note(
                report,
                resource.line,
                format!("session.updateActivationEnvironment = {}", resource.value),
            ),
        }
    }

    /// The commands fluxland runs when a switch flips
    /// (`session.switch.lidClose` and its kin), as vaht's switch bindings.
    fn convert_switches(&mut self, report: &mut Report) -> Vec<(&'static str, Value, usize)> {
        const SWITCHES: [(&str, &str); 4] = [
            ("lidClose", "lid-close"),
            ("lidOpen", "lid-open"),
            ("tabletModeOn", "tablet-mode-on"),
            ("tabletModeOff", "tablet-mode-off"),
        ];
        let mut switches = Vec::new();
        for (fluxland, vaht) in SWITCHES {
            let Some(resource) = self
                .resources
                .claim(&format!("session.switch.{fluxland}"))
                .cloned()
            else {
                continue;
            };
            if resource.value.trim().is_empty() {
                continue;
            }
            match FluxboxCommand(&resource.value).to_vaht() {
                Ok(translated) => {
                    for (reason, detail) in translated.losses {
                        report.note(self.resources.path(), resource.line, reason, detail);
                    }
                    switches.push((vaht, translated.value, resource.line));
                }
                Err(Untranslated { reason, detail }) => {
                    report.note(self.resources.path(), resource.line, reason, detail);
                }
            }
        }
        switches
    }

    /// Fluxland's wallpapers of particular workspaces:
    /// `session.screen0.workspaceN.wallpaper`, N counting from 0, become
    /// `[wallpaper.workspaces.N]`, counting from 1. A relative path is
    /// fluxland's, from its configuration directory, so it becomes
    /// absolute.
    fn convert_workspace_wallpapers(&mut self, report: &mut Report) {
        let prefix = format!("{SCREEN}workspace");
        for name in self.resources.names_with_prefix(&prefix) {
            let Some(index) = name
                .strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(".wallpaper"))
            else {
                continue;
            };
            let Some(resource) = self.resources.claim(&name).cloned() else {
                continue;
            };
            let Ok(index) = index.parse::<usize>() else {
                self.note(
                    report,
                    resource.line,
                    format!("{name} = {}", resource.value),
                );
                continue;
            };
            let path = self.absolute(&resource.value);
            let number = (index + 1).to_string();
            self.set(
                &["wallpaper", "workspaces", &number, "image"],
                Value::from(path),
            );
        }
    }

    /// Returns `path`, written in fluxland's configuration.
    ///
    /// It is as it is if absolute or from the home directory, otherwise from
    /// fluxland's configuration directory.
    fn absolute(&self, path: &str) -> String {
        if path.starts_with("~/") || path.starts_with('/') {
            path.to_owned()
        } else {
            self.resources.path().parent().map_or_else(
                || path.to_owned(),
                |directory| directory.join(path).display().to_string(),
            )
        }
    }

    /// The X resources file Xwayland loads: `session.xwayland.resources`. A
    /// relative path is fluxland's, from its configuration directory, so it
    /// becomes absolute.
    fn convert_x_resources(&mut self) {
        let Some(path) = self
            .resources
            .value("session.xwayland.resources")
            .map(str::to_owned)
        else {
            return;
        };
        let path = self.absolute(&path);
        self.set(&["xwayland", "resources"], Value::from(path));
    }

    /// The toolbar's output.
    ///
    /// `onoutput` names it; `onhead` counts heads, and head 1, or 0 for none,
    /// is vaht's primary output anyway.
    fn convert_taskbar_output(&mut self, outputs: &OutputResources, report: &mut Report) {
        let path = ["taskbar", "output"];
        if let Some(name) = self
            .resources
            .value(&format!("{SCREEN}toolbar.onoutput"))
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
        {
            self.set(&path, Value::from(name));
            return;
        }
        let Some(head) = self
            .resources
            .claim(&format!("{SCREEN}toolbar.onhead"))
            .cloned()
        else {
            return;
        };
        match head.value.parse::<usize>() {
            Ok(0 | 1) => {}
            Ok(head) if let Some(connector) = outputs.head(head) => {
                let connector = connector.to_owned();
                self.set(&path, Value::from(connector));
            }
            Ok(_) | Err(_) => self.note(
                report,
                head.line,
                format!(
                    "{} = {} (which output that head is: set [taskbar] output)",
                    head.name, head.value
                ),
            ),
        }
    }

    /// Resources whose value asks for what vaht does anyway.
    ///
    /// There is nothing to convert or report: each is a name and that value.
    const WHAT_VAHT_DOES: [(&str, &str); 10] = [
        // No guard against focus moving while the user types.
        ("session.screen0.noFocusWhileTypingDelay", "0"),
        // Resizing does not snap to edges.
        ("session.screen0.edgeResizeSnapThreshold", "0"),
        // No position overlay while a window moves.
        ("session.screen0.showwindowposition", "false"),
        // Dragging a window to the output's edge does not change workspace.
        ("session.screen0.workspacewarping", "false"),
        // Wayland windows have no size increments to keep.
        ("session.screen0.maxIgnoreIncrement", "true"),
        // Maximized windows leave the taskbar its room.
        ("session.screen0.fullMaximization", "false"),
        // Maximized windows can be moved and resized; they float first.
        ("session.screen0.maxDisableMove", "false"),
        ("session.screen0.maxDisableResize", "false"),
        // Focus moves between windows whatever output they are on.
        ("session.screen0.focusSameHead", "false"),
        // vaht lays text out at 96 dots per inch.
        ("session.dpi", "96"),
    ];

    /// The settings of workspace warping, which matter only while it is on.
    const WARPING_DETAILS: [&str; 4] = [
        "workspacewarpinghorizontal",
        "workspacewarpingvertical",
        "workspacewarpinghorizontaloffset",
        "workspacewarpingverticaloffset",
    ];

    /// Marks used the resources that ask for what vaht does anyway.
    ///
    /// It also marks the details of workspace warping when it is off.
    fn accept_what_vaht_does(&mut self) {
        for (name, value) in Self::WHAT_VAHT_DOES {
            self.resources.accept_default(name, value);
        }
        let is_warping_off = self
            .resources
            .value(&format!("{SCREEN}workspacewarping"))
            .is_some_and(|value| value.eq_ignore_ascii_case("false"));
        if is_warping_off {
            for detail in Self::WARPING_DETAILS {
                self.resources.claim(&format!("{SCREEN}{detail}"));
            }
        }
    }

    /// The `[focus]` section.
    fn convert_focus(&mut self, report: &mut Report) {
        if let Some(model) = self
            .resources
            .claim(&format!("{SCREEN}focusModel"))
            .cloned()
        {
            let vaht = match model.value.as_str() {
                "ClickFocus" | "ClickToFocus" => Some("click"),
                "MouseFocus" | "SloppyFocus" => Some("sloppy"),
                "StrictMouseFocus" => Some("strict-sloppy"),
                _ => None,
            };
            match vaht {
                Some(vaht) => self.set(&["focus", "model"], Value::from(vaht)),
                None => report.note(
                    self.resources.path(),
                    model.line,
                    Reason::NotYetInVaht,
                    format!("the focus model {}", model.value),
                ),
            }
        }
        self.convert_flag("autoRaise", &["focus", "auto_raise"]);
        self.convert_flag("clickRaises", &["focus", "raise_on_click"]);
        self.convert_flag("focusNewWindows", &["focus", "focus_new_windows"]);
        if let Some(delay) = self.number("session.autoRaiseDelay") {
            self.set(
                &["focus", "auto_raise_delay_milliseconds"],
                Value::from(delay),
            );
        }
    }

    /// The `[placement]` section.
    fn convert_placement(&mut self, report: &mut Report) {
        if let Some(strategy) = self
            .resources
            .claim(&format!("{SCREEN}windowPlacement"))
            .cloned()
        {
            let vaht = match strategy.value.as_str() {
                "RowSmartPlacement" | "RowMinOverlapPlacement" => Some("row"),
                "ColSmartPlacement" | "ColMinOverlapPlacement" => Some("column"),
                "CascadePlacement" => Some("cascade"),
                "UnderMousePlacement" => Some("under-pointer"),
                "CenterPlacement" => Some("center"),
                _ => None,
            };
            match vaht {
                Some(vaht) => self.set(&["placement", "strategy"], Value::from(vaht)),
                None => report.note(
                    self.resources.path(),
                    strategy.line,
                    Reason::NotYetInVaht,
                    format!("the placement {}", strategy.value),
                ),
            }
        }
        if let Some(direction) = self
            .resources
            .value(&format!("{SCREEN}rowPlacementDirection"))
        {
            let vaht = if direction == "RightToLeft" {
                "right-to-left"
            } else {
                "left-to-right"
            };
            self.set(&["placement", "row_direction"], Value::from(vaht));
        }
        if let Some(direction) = self
            .resources
            .value(&format!("{SCREEN}colPlacementDirection"))
        {
            let vaht = if direction == "BottomToTop" {
                "bottom-to-top"
            } else {
                "top-to-bottom"
            };
            self.set(&["placement", "column_direction"], Value::from(vaht));
        }
    }

    /// The `[windows]` section.
    fn convert_windows(&mut self, report: &mut Report) {
        if let Some(distance) = self.number(&format!("{SCREEN}edgeSnapThreshold")) {
            self.set(&["windows", "edge_snap_distance"], Value::from(distance));
        }
        if let Some(interval) = self.number("session.doubleClickInterval") {
            self.set(
                &["windows", "double_click_milliseconds"],
                Value::from(interval),
            );
        }
        self.convert_flag("opaqueResize", &["windows", "opaque_resize"]);
        // The delay between live resizes matters only with them.
        let is_outline_resize = self
            .resources
            .value(&format!("{SCREEN}opaqueResize"))
            .is_some_and(|value| value.eq_ignore_ascii_case("false"));
        if is_outline_resize {
            self.resources.claim(&format!("{SCREEN}opaqueResizeDelay"));
        }
        self.convert_flag("allowRemoteActions", &["ipc", "allow_commands"]);
        self.convert_snapping(report);
        self.convert_flag("clientMenu.usePixmap", &["menus", "window_icons"]);
        // Fluxbox's -1 turns tooltips off.
        match self.number(&format!("{SCREEN}tooltipDelay")) {
            Some(delay) if delay < 0 => {
                self.set(&["taskbar", "tooltips", "enabled"], Value::from(false));
            }
            Some(delay) => self.set(
                &["taskbar", "tooltips", "delay_milliseconds"],
                Value::from(delay),
            ),
            None => {}
        }
        for (state, key) in [("focus", "focused_alpha"), ("unfocus", "unfocused_alpha")] {
            if let Some(alpha) = self.number(&format!("{SCREEN}window.{state}.alpha")) {
                self.set(&["windows", key], Value::from(alpha.clamp(0, 255)));
            }
        }
        // vaht moves windows as they are dragged; an outline move is not
        // built.
        if let Some(resource) = self
            .resources
            .claim(&format!("{SCREEN}opaqueMove"))
            .cloned()
            && !resource.value.eq_ignore_ascii_case("true")
        {
            self.note(
                report,
                resource.line,
                "an outline move (opaqueMove: false)".to_owned(),
            );
        }
        for side in ["left", "right"] {
            let Some(resource) = self
                .resources
                .claim(&format!("{SCREEN}titlebar.{side}"))
                .cloned()
            else {
                continue;
            };
            let mut buttons = Array::new();
            for name in resource.value.split_whitespace() {
                match name {
                    "Shade" | "Stick" | "Minimize" | "Maximize" | "Close" => {
                        buttons.push(name.to_ascii_lowercase());
                    }
                    // Fluxbox's menu icon opens the window menu.
                    "MenuIcon" => buttons.push("menu".to_owned()),
                    other => report.note(
                        self.resources.path(),
                        resource.line,
                        Reason::NotYetInVaht,
                        format!("the titlebar button {other}"),
                    ),
                }
            }
            self.set(
                &["windows", "frame", "titlebar_buttons", side],
                Value::Array(buttons),
            );
        }
        self.convert_decoration(report);
        self.convert_titlebar_icon();
    }

    /// `defaultDeco`: whether frames have a handle. Frames without a
    /// titlebar are not in vaht yet.
    fn convert_decoration(&mut self, report: &mut Report) {
        let Some(resource) = self
            .resources
            .claim(&format!("{SCREEN}defaultDeco"))
            .cloned()
        else {
            return;
        };
        let Some(decoration) = Decoration::parse(&resource.value) else {
            self.note(
                report,
                resource.line,
                format!("the decoration {}: no preset or mask", resource.value),
            );
            return;
        };
        if !decoration.has_titlebar {
            self.note(
                report,
                resource.line,
                format!("windows without a titlebar ({})", resource.value),
            );
        }
        self.set(
            &["windows", "frame", "handle"],
            Value::from(decoration.has_handle),
        );
    }

    /// Whether titlebars show the window's icon.
    ///
    /// Fluxbox shows it when tabs are in the titlebar (`tabs.intitlebar`) and
    /// tabs show icons (`tabs.usePixmap`), as both are by default. Tabs
    /// themselves are gone.
    fn convert_titlebar_icon(&mut self) {
        let is_on =
            |value: Option<&str>| value.is_none_or(|value| value.eq_ignore_ascii_case("true"));
        let in_titlebar = self
            .resources
            .value(&format!("{SCREEN}tabs.intitlebar"))
            .map(str::to_owned);
        let with_icons = self
            .resources
            .value(&format!("{SCREEN}tabs.usePixmap"))
            .map(str::to_owned);
        if in_titlebar.is_none() && with_icons.is_none() {
            return;
        }
        let shows_icon = is_on(in_titlebar.as_deref()) && is_on(with_icons.as_deref());
        self.set(&["windows", "frame", "icon"], Value::from(shows_icon));
    }

    /// The `[workspaces]` section: Fluxbox's count, with its names.
    ///
    /// The names are a comma-separated list, often with a trailing comma;
    /// unnamed workspaces get vaht's default names.
    fn convert_workspaces(&mut self) {
        let count = self.number(&format!("{SCREEN}workspaces"));
        let listed: Vec<String> = self
            .resources
            .value(&format!("{SCREEN}workspaceNames"))
            .map(|names| {
                names
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let count = count
            .and_then(|count| usize::try_from(count).ok())
            .unwrap_or(listed.len());
        if count == 0 {
            return;
        }
        let names: Array = (0..count)
            .map(|index| {
                listed
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("Workspace {}", index + 1))
            })
            .collect();
        self.set(&["workspaces", "names"], Value::Array(names));
    }

    /// The `[taskbar]` section, from the toolbar's and iconbar's resources.
    fn convert_taskbar(&mut self, report: &mut Report) {
        let toolbar = |name: &str| format!("{SCREEN}toolbar.{name}");
        self.convert_flag("toolbar.visible", &["taskbar", "enabled"]);
        if let Some(placement) = self.resources.claim(&toolbar("placement")).cloned() {
            let value = placement.value.to_ascii_lowercase();
            let edge = ["top", "bottom"]
                .into_iter()
                .find(|edge| value.starts_with(edge));
            match edge {
                Some(edge) => {
                    self.set(&["taskbar", "edge"], Value::from(edge));
                    let align = ["left", "center", "right"]
                        .into_iter()
                        .find(|align| value.ends_with(align))
                        .unwrap_or("center");
                    self.set(&["taskbar", "align"], Value::from(align));
                }
                None => self.note(
                    report,
                    placement.line,
                    format!("a taskbar along the {} side", placement.value),
                ),
            }
        }
        if let Some(covers) = self.resources.value(&toolbar("maxOver")) {
            let reserves = !covers.eq_ignore_ascii_case("true");
            self.set(&["taskbar", "reserve_space"], Value::from(reserves));
        }
        if let Some(width) = self.resources.claim(&toolbar("widthPercent")).cloned() {
            match width.value.parse::<i64>() {
                Ok(percent @ 1..=100) => {
                    self.set(&["taskbar", "width_percent"], Value::from(percent));
                }
                Ok(_) | Err(_) => self.note(
                    report,
                    width.line,
                    format!("the toolbar width {}", width.value),
                ),
            }
        }
        self.convert_flag("toolbar.autoHide", &["taskbar", "auto_hide"]);
        if let Some(delay) = self.number(&toolbar("autoHideDelay")) {
            self.set(
                &["taskbar", "auto_hide_delay_milliseconds"],
                Value::from(delay),
            );
        }
        if let Some(tools) = self.resources.claim(&toolbar("tools")).cloned() {
            let mut widgets = Array::new();
            for tool in tools
                .value
                .split(',')
                .map(str::trim)
                .filter(|tool| !tool.is_empty())
            {
                let widget = match tool.to_ascii_lowercase().as_str() {
                    "prevworkspace" => Some("workspace-previous"),
                    "workspacename" => Some("workspace-name"),
                    "nextworkspace" => Some("workspace-next"),
                    "prevwindow" => Some("window-previous"),
                    "nextwindow" => Some("window-next"),
                    "iconbar" => Some("window-list"),
                    "systemtray" => Some("tray"),
                    "clock" => Some("clock"),
                    _ => None,
                };
                if let Some(widget) = widget {
                    widgets.push(widget);
                } else if !self.convert_toolbar_button((tool, tools.line), &mut widgets, report) {
                    self.note(report, tools.line, format!("the toolbar tool {tool}"));
                }
            }
            self.set(&["taskbar", "widgets"], Value::Array(widgets));
        }
        self.convert_clock(report);
        self.convert_window_list(report);
        self.convert_tray_pins();
        for (name, default) in [("height", "0"), ("autoRaise", "false"), ("layer", "Dock")] {
            self.resources.accept_default(&toolbar(name), default);
        }
    }

    /// fluxland's snap zones and layout picker: `enableWindowSnapping`,
    /// `snapZoneThreshold`, `snapLayoutPicker`, `snapLayoutPickerSize`,
    /// `snapLayoutPickerColumns` and `snapLayouts`.
    fn convert_snapping(&mut self, report: &mut Report) {
        let section = ["windows", "snapping"];
        self.convert_flag("enableWindowSnapping", &[section[0], section[1], "enabled"]);
        self.convert_flag(
            "snapLayoutPicker",
            &[section[0], section[1], "layout_picker"],
        );
        for (resource, key) in [
            ("snapZoneThreshold", "zone_distance"),
            ("snapLayoutPickerSize", "picker_size"),
            ("snapLayoutPickerColumns", "picker_columns"),
        ] {
            if let Some(number) = self.number(&format!("{SCREEN}{resource}")) {
                self.set(&[section[0], section[1], key], Value::from(number.max(0)));
            }
        }
        let Some(layouts) = self
            .resources
            .claim(&format!("{SCREEN}snapLayouts"))
            .cloned()
        else {
            return;
        };
        match Self::snap_layouts(&layouts.value) {
            Some(converted) => self.set(
                &[section[0], section[1], "layouts"],
                Value::Array(converted),
            ),
            None => self.note(
                report,
                layouts.line,
                format!(
                    "the snap layouts {} (cells vaht cannot read)",
                    layouts.value
                ),
            ),
        }
    }

    /// Converts fluxland's `snapLayouts`: layouts split at `;`, cells at
    /// blanks, each `x,y,width,height` in percent; to vaht's cells in
    /// thousandths. None if a cell is not one.
    fn snap_layouts(text: &str) -> Option<Array> {
        let layouts = text
            .split(';')
            .filter(|layout| !layout.trim().is_empty())
            .map(|layout| {
                let cells = layout
                    .split_whitespace()
                    .map(|cell| {
                        let numbers = cell
                            .split(',')
                            .map(|number| number.trim().parse::<f64>().ok())
                            .collect::<Option<Vec<f64>>>()?;
                        let [x, y, width, height] = numbers.as_slice() else {
                            return None;
                        };
                        let thousandths: Array = [x, y, width, height]
                            .into_iter()
                            .map(|percent| {
                                #[expect(
                                    clippy::cast_possible_truncation,
                                    reason = "percentages to 100, rounded"
                                )]
                                let rounded = (percent * 10.0).round() as i64;
                                rounded
                            })
                            .collect();
                        Some(Value::Array(thousandths))
                    })
                    .collect::<Option<Array>>()?;
                Some(Value::Array(cells))
            })
            .collect::<Option<Array>>()?;
        Some(layouts)
    }

    /// The tray's pins and fluxland's `systray.activationGrace`.
    ///
    /// The pins come from `systray.pinLeft` and `systray.pinRight` (item
    /// names, split at commas and spaces as Fluxbox splits them).
    fn convert_tray_pins(&mut self) {
        for (side, key) in [("pinLeft", "pin_left"), ("pinRight", "pin_right")] {
            let Some(names) = self.resources.value(&format!("{SCREEN}systray.{side}")) else {
                continue;
            };
            let pins: Array = names
                .split([',', ' '])
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .collect();
            self.set(&["taskbar", "tray", key], Value::Array(pins));
        }
        if let Some(grace) = self.number(&format!("{SCREEN}systray.activationGrace")) {
            self.set(
                &["taskbar", "tray", "activation_grace_milliseconds"],
                Value::from(grace.max(0)),
            );
        }
    }

    /// The clock's format, from `strftimeFormat`, if vaht reads it.
    fn convert_clock(&mut self, report: &mut Report) {
        let Some(format) = self
            .resources
            .claim(&format!("{SCREEN}strftimeFormat"))
            .cloned()
        else {
            return;
        };
        let sample = jiff::civil::date(2026, 1, 1)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC);
        let is_readable =
            sample.is_ok_and(|sample| jiff::fmt::strtime::format(&format.value, &sample).is_ok());
        if is_readable {
            self.set(&["taskbar", "clock", "format"], Value::from(format.value));
        } else {
            report.note(
                self.resources.path(),
                format.line,
                Reason::Unreadable,
                format!("the clock format {}", format.value),
            );
        }
    }

    /// The window list, from the iconbar's mode and width.
    fn convert_window_list(&mut self, report: &mut Report) {
        if let Some(mode) = self
            .resources
            .claim(&format!("{SCREEN}iconbar.mode"))
            .cloned()
        {
            let (matcher, losses) = ClientPattern::new(&mode.value).matcher();
            for (reason, lost) in losses {
                report.note(self.resources.path(), mode.line, reason, lost);
            }
            self.set(
                &["taskbar", "window_list", "show"],
                Value::InlineTable(matcher),
            );
        }
        self.convert_entry_width(report);
        self.convert_flag("iconbar.usePixmap", &["taskbar", "window_list", "icons"]);
        // The vaht style's taskbar.window-list.entry padding is half of it each
        // side; another value is reported, for the vaht style to change.
        self.resources
            .accept_default(&format!("{SCREEN}iconbar.iconTextPadding"), "10");
    }

    /// Converts how wide the window list's entries are. Fluxbox's
    /// `Relative` alignment (its default) shares the whole list, as vaht's
    /// default `"fill"` does, and ignores `iconWidth`; `Left` keeps
    /// entries at most `iconWidth` wide, from the left. Others come as near
    /// as vaht goes, and are reported.
    fn convert_entry_width(&mut self, report: &mut Report) {
        /// Fluxbox's `iconWidth` when `init` does not say.
        const DEFAULT_ICON_WIDTH: i64 = 128;
        let width = self
            .number(&format!("{SCREEN}iconbar.iconWidth"))
            .unwrap_or(DEFAULT_ICON_WIDTH);
        let Some(alignment) = self
            .resources
            .claim(&format!("{SCREEN}iconbar.alignment"))
            .cloned()
        else {
            return;
        };
        let limited = match alignment.value.to_ascii_lowercase().as_str() {
            "relative" => false,
            "left" => true,
            "right" => {
                let what = "iconbar.alignment Right: entries start at the list's left".to_owned();
                self.note(report, alignment.line, what);
                true
            }
            other => {
                let what = format!("iconbar.alignment {other}: entries share the list equally");
                self.note(report, alignment.line, what);
                false
            }
        };
        if limited {
            let mut entry_width = toml_edit::InlineTable::new();
            entry_width.insert("max", Value::from(width));
            self.set(
                &["taskbar", "window_list", "entry_width"],
                Value::InlineTable(entry_width),
            );
        }
    }

    /// Notes that what `init` says on line `line` is not in vaht yet.
    fn note(&self, report: &mut Report, line: usize, what: String) {
        report.note(self.resources.path(), line, Reason::NotYetInVaht, what);
    }

    /// Converts a `true`/`false` screen resource to the setting at `path`.
    fn convert_flag(&mut self, resource: &str, path: &[&str]) {
        if let Some(value) = self.resources.value(&format!("{SCREEN}{resource}")) {
            let is_on = value.eq_ignore_ascii_case("true");
            self.set(path, Value::from(is_on));
        }
    }

    /// Returns the resource `name` as a whole number, if it is one.
    fn number(&mut self, name: &str) -> Option<i64> {
        self.resources
            .value(name)
            .and_then(|value| value.parse().ok())
    }

    /// Sets the setting at `path` (sections, then the key) to `value`,
    /// unless that is vaht's default anyway.
    ///
    /// An interface setting is one of an interface variant, which every output
    /// then shows.
    fn set(&mut self, path: &[&str], value: Value) {
        if interface::setting_of(path).is_some() {
            let built_in = Config::built_in_interface();
            if built_in.get(path) != plain_data(&value).as_ref() {
                self.set_anyway(&[Interface::KEY, "variant"], Value::from(INTERFACE_VARIANT));
                let variant = [&[InterfaceVariants::KEY, INTERFACE_VARIANT], path].concat();
                self.set_anyway(&variant, value);
            }
            return;
        }
        let Some((key, sections)) = path.split_last() else {
            return;
        };
        let default = sections
            .iter()
            .try_fold(self.defaults.as_table(), |table, section| {
                table.get(section).and_then(Item::as_table)
            })
            .and_then(|table| table.get(key))
            .and_then(Item::as_value);
        if !default.is_some_and(|default| Self::same(default, &value)) {
            self.set_anyway(path, value);
        }
    }

    /// Sets the setting at `path`, as [`Self::set`], whatever vaht's default is.
    fn set_anyway(&mut self, path: &[&str], value: Value) {
        let Some((key, sections)) = path.split_last() else {
            return;
        };
        let mut table = self.document.as_table_mut();
        for section in sections {
            table = table
                .entry(section)
                .or_insert_with(|| {
                    // A section with only subsections needs no header.
                    let mut new = Table::new();
                    new.set_implicit(true);
                    Item::Table(new)
                })
                .as_table_mut()
                .expect("settings sections are tables");
        }
        table.insert(key, Item::Value(value));
    }

    /// Returns whether two values are equal, whatever their formatting.
    fn same(first: &Value, second: &Value) -> bool {
        let bare = |value: &Value| {
            let mut value = value.clone();
            value.decor_mut().clear();
            if let Value::Array(array) = &mut value {
                array.fmt();
            }
            value.to_string()
        };
        bare(first) == bare(second)
    }

    /// Reports every resource the conversion did not use.
    fn report_unused(&self, report: &mut Report) {
        for resource in self.resources.unused() {
            let short = resource.name.strip_prefix(SCREEN).unwrap_or(&resource.name);
            let dropped = DROPPED
                .iter()
                .find(|(fragment, _)| short.contains(fragment));
            let is_opaque = short.ends_with("alpha") && resource.value == "255";
            let (reason, why) = match (dropped, is_opaque) {
                (Some((_, why)), _) => (Reason::Dropped, *why),
                (None, true) => (Reason::Dropped, "fully opaque is the default"),
                (None, false) => (Reason::NotYetInVaht, "no vaht setting yet"),
            };
            report.note(
                self.resources.path(),
                resource.line,
                reason,
                format!("{} = {} ({why})", resource.name, resource.value),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn input_emulation_is_converted() {
        let init = "session.xwayland.inputEmulation.allow:\tsteam, xdotool\n\
                    session.xwayland.inputEmulation:\tdeny\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(
            document.to_string(),
            "[xwayland.input_emulation]\ndefault = \"deny\"\nallow = [\"steam\", \"xdotool\"]\n"
        );
        assert!(report.notes().is_empty(), "{report}");
    }

    #[test]
    fn the_activation_environment_setting_is_converted() {
        let convert = |value: &str| {
            let init = format!("session.updateActivationEnvironment: {value}\n");
            let mut report = Report::default();
            let document = InitFile::new(Resources::parse(Path::new("init"), &init))
                .convert(&mut report)
                .settings;
            (document.to_string(), report.notes().len())
        };
        assert_eq!(convert("auto"), (String::new(), 0), "the default");
        assert_eq!(
            convert("true"),
            (
                "[session]\nupdate_activation_environment = \"always\"\n".to_owned(),
                0
            )
        );
        assert_eq!(convert("no").1, 0);
        assert_eq!(convert("sometimes").1, 1, "reported");
    }

    #[test]
    fn the_menu_icon_becomes_the_menu_button_and_other_buttons_are_still_reported() {
        let init = "session.screen0.titlebar.left:\tMenuIcon Stick\n\
                    session.screen0.titlebar.right:\tLHalf Close\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(
            document.to_string(),
            "[interface]\nvariant = \"fluxbox\"\n\n\
             [interface_variants.fluxbox.windows.frame.titlebar_buttons]\n\
             left = [\"menu\", \"stick\"]\nright = [\"close\"]\n"
        );
        assert_eq!(report.notes().len(), 1, "LHalf has no button in vaht");
    }

    #[test]
    fn only_settings_that_differ_from_the_defaults_are_written() {
        let init = "session.screen0.focusModel:\tClickFocus
session.screen0.windowPlacement:\tRowMinOverlapPlacement
session.screen0.titlebar.right:\tShade Minimize Maximize Close
session.screen0.workspaces:\t4
session.screen0.workspaceNames:\tWorkspace 1,Workspace 2,Workspace 3,Workspace 4,
session.screen0.edgeSnapThreshold:\t10
session.screen0.tabs.usePixmap:\ttrue
session.screen0.toolbar.alpha:\t255
session.screen0.toolbar.widthPercent:\t80
";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(
            document.to_string(),
            "[interface]\nvariant = \"fluxbox\"\n\n\
             [interface_variants.fluxbox.windows.frame.titlebar_buttons]\n\
             right = [\"shade\", \"minimize\", \"maximize\", \"close\"]\n\n\
             [taskbar]\nwidth_percent = 80\n"
        );
        let reasons: Vec<_> = report
            .notes()
            .iter()
            .map(|note| (note.line, note.reason))
            .collect();
        assert_eq!(
            reasons,
            [(8, Reason::Dropped)],
            "the opaque alpha; tabs showing icons converted to vaht's default"
        );
    }

    #[test]
    fn tabs_in_the_titlebar_with_icons_give_the_titlebar_its_icon() {
        let (settings, notes) = converted_iconbar(
            "session.screen0.tabs.intitlebar:\ttrue\n\
             session.screen0.tabs.usePixmap:\ttrue\n",
        );
        assert_eq!(settings, "", "the icon is vaht's default");
        assert_eq!(notes, Vec::<String>::new());
    }

    #[rstest::rstest]
    #[case::no_icons("session.screen0.tabs.usePixmap:\tfalse\n")]
    #[case::tabs_outside("session.screen0.tabs.intitlebar:\tfalse\n")]
    fn tabs_without_icons_or_outside_the_titlebar_leave_it_without(#[case] init: &str) {
        let (settings, _) = converted_iconbar(init);
        assert_eq!(
            settings,
            "[interface]\nvariant = \"fluxbox\"\n\n\
             [interface_variants.fluxbox.windows.frame]\nicon = false\n"
        );
    }

    #[test]
    fn the_tooltip_delay_converts_and_minus_one_turns_tooltips_off() {
        let convert = |init: &str| {
            let mut report = Report::default();
            InitFile::new(Resources::parse(Path::new("init"), init))
                .convert(&mut report)
                .settings
                .to_string()
        };
        assert_eq!(
            convert("session.screen0.tooltipDelay:\t200\n"),
            "[taskbar.tooltips]\ndelay_milliseconds = 200\n"
        );
        assert_eq!(
            convert("session.screen0.tooltipDelay:\t-1\n"),
            "[taskbar.tooltips]\nenabled = false\n"
        );
    }

    #[test]
    fn snapping_converts_with_its_layouts_in_thousandths() {
        let init = "session.screen0.enableWindowSnapping:\ttrue\n\
                    session.screen0.snapLayoutPicker:\ttrue\n\
                    session.screen0.snapLayouts:\t0,0,66.7,100 66.7,0,33.3,100;0,0,50,100 \
                    50,0,50,100\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(
            document.to_string(),
            "[windows.snapping]\n\
             layouts = [[[0, 0, 667, 1000], [667, 0, 333, 1000]], [[0, 0, 500, 1000], [500, 0, \
             500, 1000]]]\n"
        );
        assert!(report.notes().is_empty(), "{report}");
    }

    #[test]
    fn snapping_turned_off_is_written_since_vaht_turns_it_on() {
        let init = "session.screen0.enableWindowSnapping:\tfalse\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(
            document.to_string(),
            "[windows.snapping]\nenabled = false\n"
        );
    }

    #[test]
    fn a_layout_picker_turned_off_is_written_since_vaht_turns_it_on() {
        let init = "session.screen0.snapLayoutPicker:\tfalse\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(
            document.to_string(),
            "[interface]\nvariant = \"fluxbox\"\n\n\
             [interface_variants.fluxbox.windows.snapping]\nlayout_picker = false\n"
        );
    }

    #[test]
    fn the_menu_search_converts() {
        let init = "session.menuSearch:\tsomewhere\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(document.to_string(), "[menus]\nsearch = \"anywhere\"\n");
    }

    #[rstest::rstest]
    #[case::smart_rows("RowSmartPlacement", "")]
    #[case::min_overlap_rows("RowMinOverlapPlacement", "")]
    #[case::smart_columns("ColSmartPlacement", "column")]
    #[case::min_overlap_columns("ColMinOverlapPlacement", "column")]
    #[case::cascade("CascadePlacement", "cascade")]
    fn fluxboxs_placements_become_vahts_row_and_column(
        #[case] given: &str,
        #[case] expected: &str,
    ) {
        let init = format!("session.screen0.windowPlacement:\t{given}\n");
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), &init))
            .convert(&mut report)
            .settings;
        let written = if expected.is_empty() {
            String::new()
        } else {
            format!("[placement]\nstrategy = \"{expected}\"\n")
        };
        assert_eq!(document.to_string(), written, "row is the default");
        assert!(report.notes().is_empty(), "{report}");
    }

    #[rstest::rstest]
    #[case::from_home_is_the_default("~/.Xresources", "")]
    #[case::absolute("/etc/X11/Xresources", "/etc/X11/Xresources")]
    #[case::relative_to_fluxland("Xresources", "/home/me/.config/fluxland/Xresources")]
    fn the_x_resources_file_converts(#[case] given: &str, #[case] expected: &str) {
        let init = format!("session.xwayland.resources:\t{given}\n");
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(
            Path::new("/home/me/.config/fluxland/init"),
            &init,
        ))
        .convert(&mut report)
        .settings;
        let written = if expected.is_empty() {
            String::new()
        } else {
            format!("[xwayland]\nresources = \"{expected}\"\n")
        };
        assert_eq!(document.to_string(), written);
        assert!(report.notes().is_empty(), "{report}");
    }

    #[test]
    fn workspace_wallpapers_convert_counting_from_one() {
        let init = "session.screen0.workspace0.wallpaper:\t~/a.png\n\
                    session.screen0.workspace2.wallpaper:\tb.png\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(
            Path::new("/home/me/.config/fluxland/init"),
            init,
        ))
        .convert(&mut report)
        .settings;
        assert_eq!(
            document.to_string(),
            "[wallpaper.workspaces.1]\nimage = \"~/a.png\"\n\n\
             [wallpaper.workspaces.3]\nimage = \"/home/me/.config/fluxland/b.png\"\n"
        );
        assert!(report.notes().is_empty(), "{report}");
    }

    #[test]
    fn settings_asking_for_what_vaht_does_need_nothing() {
        let init = "session.screen0.workspacewarping:\tfalse\n\
                    session.screen0.workspacewarpinghorizontaloffset:\t1\n\
                    session.dpi:\t96\n\
                    session.screen0.noFocusWhileTypingDelay:\t250\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(document.to_string(), "");
        let notes: Vec<String> = report.notes().iter().map(ToString::to_string).collect();
        assert_eq!(
            notes.len(),
            1,
            "only the typing delay vaht lacks: {notes:?}"
        );
        assert!(notes[0].contains("noFocusWhileTypingDelay"), "{notes:?}");
    }

    #[test]
    fn an_opaque_resize_is_kept_and_an_opaque_move_is_vahts_own() {
        let init = "session.screen0.opaqueResize:\ttrue\nsession.screen0.opaqueMove:\ttrue\n";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(document.to_string(), "[windows]\nopaque_resize = true\n");
        assert!(report.notes().is_empty(), "{report}");
    }

    #[test]
    fn the_decoration_says_whether_frames_have_a_handle() {
        let convert = |value: &str| {
            let init = format!("session.screen0.defaultDeco:\t{value}\n");
            let mut report = Report::default();
            let document = InitFile::new(Resources::parse(Path::new("init"), &init))
                .convert(&mut report)
                .settings;
            (document.to_string(), report.notes().len())
        };
        assert_eq!(
            convert("0x3fd"),
            (String::new(), 0),
            "everything but the handle: vaht's default"
        );
        let shown = "[interface]\nvariant = \"fluxbox\"\n\n\
                     [interface_variants.fluxbox.windows.frame]\nhandle = true\n"
            .to_owned();
        assert_eq!(convert("NORMAL"), (shown.clone(), 0));
        assert_eq!(convert("1023"), (shown, 0), "all ten bits, in decimal");
        assert_eq!(convert("TINY"), (String::new(), 0));
        assert_eq!(convert("NONE"), (String::new(), 1), "no titlebar: reported");
        assert_eq!(convert("sideways"), (String::new(), 1), "not a decoration");
    }

    /// Converts the iconbar resources `init` gives; returns the settings
    /// written and the notes.
    fn converted_iconbar(init: &str) -> (String, Vec<String>) {
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        let notes = report.notes().iter().map(ToString::to_string).collect();
        (document.to_string(), notes)
    }

    #[test]
    fn a_relative_iconbar_fills_the_list_whatever_its_icon_width() {
        let (settings, notes) = converted_iconbar(
            "session.screen0.iconbar.alignment:\tRelative\n\
             session.screen0.iconbar.iconWidth:\t128\n",
        );
        assert_eq!(settings, "", "fill is vaht's default");
        assert_eq!(notes, Vec::<String>::new());
    }

    #[test]
    fn a_left_iconbar_keeps_entries_at_most_its_icon_width() {
        let (settings, notes) = converted_iconbar(
            "session.screen0.iconbar.alignment:\tLeft\n\
             session.screen0.iconbar.iconWidth:\t150\n",
        );
        assert_eq!(
            settings,
            "[taskbar.window_list]\nentry_width = { max = 150 }\n"
        );
        assert_eq!(notes, Vec::<String>::new());
    }

    #[test]
    fn a_right_iconbar_keeps_its_icon_width_and_is_reported() {
        let (settings, notes) = converted_iconbar("session.screen0.iconbar.alignment:\tRight\n");
        assert_eq!(
            settings,
            "[taskbar.window_list]\nentry_width = { max = 128 }\n"
        );
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("Right"), "{notes:?}");
    }

    #[test]
    fn a_toolbar_button_keeps_its_label_and_each_mouse_buttons_command() {
        let (settings, notes) = converted_iconbar(
            "session.screen0.toolbar.tools:\tbutton.menu, iconbar\n\
             session.screen0.toolbar.button.menu.label:\tMenu\n\
             session.screen0.toolbar.button.menu.commands:\t\
             RootMenu::WorkspaceMenu: :NextWorkspace\n",
        );
        assert_eq!(
            settings,
            "[taskbar.buttons.menu]\nlabel = \"Menu\"\n\n\
             [taskbar.buttons.menu.clicks]\nLeft = \"root-menu\"\n\
             Middle = \"workspace-menu\"\nScrollUp = \"workspace next\"\n\n\
             [interface]\nvariant = \"fluxbox\"\n\n\
             [interface_variants.fluxbox.taskbar]\n\
             widgets = [\"button:menu\", \"window-list\"]\n",
            "two colons together skip no mouse button; a space between does"
        );
        assert_eq!(notes, Vec::<String>::new());
    }

    #[test]
    fn a_toolbar_button_fluxbox_leaves_off_is_left_off_and_reported() {
        let (settings, notes) = converted_iconbar(
            "session.screen0.toolbar.tools:\tbutton.menu, iconbar\n\
             session.screen0.toolbar.button.menu.commands:\tRootMenu\n",
        );
        assert_eq!(
            settings,
            "[interface]\nvariant = \"fluxbox\"\n\n\
             [interface_variants.fluxbox.taskbar]\nwidgets = [\"window-list\"]\n"
        );
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("has no label"), "{notes:?}");
    }

    #[test]
    fn a_toolbar_button_command_a_click_cannot_run_is_reported() {
        let (settings, notes) = converted_iconbar(
            "session.screen0.toolbar.tools:\tbutton.go\n\
             session.screen0.toolbar.button.go.label:\tGo\n\
             session.screen0.toolbar.button.go.commands:\t\
             ToggleCmd {Raise} {Lower} : RelabelButton button.go Stop\n",
        );
        assert!(!settings.contains("clicks"), "{settings}");
        assert_eq!(notes.len(), 2, "{notes:?}");
    }

    #[test]
    fn the_toolbar_becomes_the_taskbar() {
        let init = "session.screen0.toolbar.placement:\tTopLeft
session.screen0.toolbar.tools:\tprevworkspace, iconbar, systemtray, clock
session.screen0.toolbar.maxOver:\ttrue
session.screen0.strftimeFormat:\t%H:%M:%S
session.screen0.iconbar.mode:\t{static groups} (workspace) (minimized=no)
session.screen0.iconbar.iconWidth:\t200
session.screen0.iconbar.usePixmap:\tfalse
session.screen0.toolbar.widthPercent:\t100
session.screen0.systray.pinLeft:\tnm-applet, Discord
session.screen0.systray.pinRight:\t
";
        let mut report = Report::default();
        let document = InitFile::new(Resources::parse(Path::new("init"), init))
            .convert(&mut report)
            .settings;
        assert_eq!(
            document.to_string(),
            "[interface]\nvariant = \"fluxbox\"\n\n\
             [interface_variants.fluxbox.taskbar]\nedge = \"top\"\n\
             widgets = [\"workspace-previous\", \"window-list\", \"tray\", \"clock\"]\n\n\
             [interface_variants.fluxbox.taskbar.clock]\nformat = \"%H:%M:%S\"\n\n\
             [taskbar]\nalign = \"left\"\nreserve_space = false\n\n\
             [taskbar.window_list]\nshow = { workspace = \"current\", minimized = false }\n\
             icons = false\n\n\
             [taskbar.tray]\npin_left = [\"nm-applet\", \"Discord\"]\n"
        );
        let notes: Vec<String> = report.notes().iter().map(ToString::to_string).collect();
        assert_eq!(notes, Vec::<String>::new(), "everything converts");
    }
}
