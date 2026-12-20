use serde::{Deserialize, Serialize};

/// Axis-aligned rectangle in either physical or logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn center(&self) -> (i32, i32) {
        (self.x + (self.w as i32) / 2, self.y + (self.h as i32) / 2)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w as i32 && y < self.y + self.h as i32
    }
}

/// Physical & logical geometry for one connected display.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: String,
    pub name: String,
    pub primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
}

/// Desktop window metadata returned by `computer_windows`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: String,
    pub app: String,
    pub title: String,
    pub bounds: Rect,
    pub focused: bool,
}

/// Interactive UI element from the OS Accessibility tree (`[u1]..[uN]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct A11yNode {
    pub r#ref: String,
    pub role: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub bounds: Rect,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub enabled: bool,
}

/// Deterministic logical-to-physical coordinate mapping (CON-250).
/// Screenshots are downscaled to `logical_width` (default 1280, preserving aspect ratio)
/// so the model aims in a clean, consistent coordinate space regardless of Retina/HiDPI scale
/// or multi-monitor virtual desktop offsets.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LogicalSpace {
    pub origin_x: i32,
    pub origin_y: i32,
    pub physical_width: u32,
    pub physical_height: u32,
    pub logical_width: u32,
    pub logical_height: u32,
}

impl LogicalSpace {
    pub const DEFAULT_LOGICAL_WIDTH: u32 = 1280;

    pub fn from_physical(origin_x: i32, origin_y: i32, physical_width: u32, physical_height: u32, target_width: Option<u32>) -> Self {
        let pw = physical_width.max(1);
        let ph = physical_height.max(1);
        let max_w = target_width.unwrap_or(Self::DEFAULT_LOGICAL_WIDTH).clamp(320, 4096);
        let (lw, lh) = if pw <= max_w {
            (pw, ph)
        } else {
            let ratio = max_w as f64 / pw as f64;
            (max_w, ((ph as f64 * ratio).round() as u32).max(1))
        };
        Self {
            origin_x,
            origin_y,
            physical_width: pw,
            physical_height: ph,
            logical_width: lw,
            logical_height: lh,
        }
    }

    pub fn logical_to_physical(&self, lx: i32, ly: i32) -> (i32, i32) {
        let sx = self.physical_width as f64 / self.logical_width.max(1) as f64;
        let sy = self.physical_height as f64 / self.logical_height.max(1) as f64;
        let px = self.origin_x + (lx as f64 * sx).round() as i32;
        let py = self.origin_y + (ly as f64 * sy).round() as i32;
        (px, py)
    }

    pub fn physical_to_logical(&self, px: i32, py: i32) -> (i32, i32) {
        let sx = self.logical_width as f64 / self.physical_width.max(1) as f64;
        let sy = self.logical_height as f64 / self.physical_height.max(1) as f64;
        let lx = ((px - self.origin_x) as f64 * sx).round() as i32;
        let ly = ((py - self.origin_y) as f64 * sy).round() as i32;
        (lx, ly)
    }

    pub fn physical_rect_to_logical(&self, r: Rect) -> Rect {
        let (lx, ly) = self.physical_to_logical(r.x, r.y);
        let (lx2, ly2) = self.physical_to_logical(r.x + r.w as i32, r.y + r.h as i32);
        Rect {
            x: lx,
            y: ly,
            w: (lx2 - lx).max(1) as u32,
            h: (ly2 - ly).max(1) as u32,
        }
    }

    pub fn logical_rect_to_physical(&self, r: Rect) -> Rect {
        let (px, py) = self.logical_to_physical(r.x, r.y);
        let (px2, py2) = self.logical_to_physical(r.x + r.w as i32, r.y + r.h as i32);
        Rect {
            x: px,
            y: py,
            w: (px2 - px).max(1) as u32,
            h: (py2 - py).max(1) as u32,
        }
    }
}

/// Mouse button for click/drag operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Low-level physical input action dispatched to the OS backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputAction {
    Move { x: i32, y: i32 },
    Click { x: i32, y: i32, button: MouseButton, count: u8 },
    Drag { from_x: i32, from_y: i32, to_x: i32, to_y: i32, button: MouseButton },
    Scroll { x: i32, y: i32, delta_x: i32, delta_y: i32 },
    Type { text: String },
    PressKey { key: String, modifiers: Vec<String> },
    FocusWindow { window_id: String },
}

/// Screenshot rendering options for `computer_screenshot`.
#[derive(Debug, Clone, Default)]
pub struct AnnotateOptions {
    pub grid: bool,
    pub grid_step: u32,
    pub som_nodes: Vec<A11yNode>,
    pub last_click: Option<(i32, i32)>,
    pub region: Option<Rect>,
    pub logical_width: Option<u32>,
}

/// Live health & capabilities reported by `GET /computer/status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputerStatus {
    pub available: bool,
    pub os: String,
    pub backend: String,
    pub display_server: String,
    pub screenshot_driver: String,
    pub input_driver: String,
    pub a11y_driver: String,
    pub stopped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked_window: Option<String>,
    pub displays_count: usize,
    pub cached_refs: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
