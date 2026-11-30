//! Graphics drawn as pictures rather than cells: the logo, icons and large text. `view::draw`
//! reserves their cells, writes a text fallback into them and returns a `Placement` for each;
//! the frontend shows the picture there through the terminal's graphics protocol, the snapshot
//! tool pastes it into the PNG. Both get the pixels from `rasterize`, from vector sources
//! (journal: vector rule; operator decision: icons and big text as pictures).

use fontdue::{Font, FontSettings};
use image::{Rgba, RgbaImage};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use resvg::{tiny_skia, usvg};

use crate::theme::Theme;

const LOGO_SVG: &str = include_str!("../../../docs/design/logo/multitool.svg");
/// The logo's eyes shut: a lid line where each pupil was.
const EYES_CLOSED: &str = r##"<rect x="143" y="53" width="24" height="5" rx="2.5" fill="#1A1D22"/>
  <rect x="348" y="53" width="24" height="5" rx="2.5" fill="#1A1D22"/>
"##;
const BOLD: &[u8] = include_bytes!("../fonts/DejaVuSansMono-Bold.ttf");

/// The icon set (docs/design/icons): 24x24 strokes in `#000000`, recoloured per use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Clock,
    Bolt,
    File,
    FilePlus,
    Branch,
    Play,
    Gear,
    Map,
    Help,
    Info,
    Send,
    Bot,
    Callback,
    Calendar,
    Terminal,
    Swap,
    Lock,
    Plus,
}

impl Icon {
    fn svg(self) -> &'static str {
        match self {
            Icon::Clock => include_str!("../../../docs/design/icons/clock.svg"),
            Icon::Bolt => include_str!("../../../docs/design/icons/bolt.svg"),
            Icon::File => include_str!("../../../docs/design/icons/file.svg"),
            Icon::FilePlus => include_str!("../../../docs/design/icons/file-plus.svg"),
            Icon::Branch => include_str!("../../../docs/design/icons/branch.svg"),
            Icon::Play => include_str!("../../../docs/design/icons/play.svg"),
            Icon::Gear => include_str!("../../../docs/design/icons/gear.svg"),
            Icon::Map => include_str!("../../../docs/design/icons/map.svg"),
            Icon::Help => include_str!("../../../docs/design/icons/help.svg"),
            Icon::Info => include_str!("../../../docs/design/icons/info.svg"),
            Icon::Send => include_str!("../../../docs/design/icons/send.svg"),
            Icon::Bot => include_str!("../../../docs/design/icons/bot.svg"),
            Icon::Callback => include_str!("../../../docs/design/icons/callback.svg"),
            Icon::Calendar => include_str!("../../../docs/design/icons/calendar.svg"),
            Icon::Terminal => include_str!("../../../docs/design/icons/terminal.svg"),
            Icon::Swap => include_str!("../../../docs/design/icons/swap.svg"),
            Icon::Lock => include_str!("../../../docs/design/icons/lock.svg"),
            Icon::Plus => include_str!("../../../docs/design/icons/plus.svg"),
        }
    }

    /// The character a terminal without graphics shows instead.
    pub fn fallback(self) -> &'static str {
        match self {
            Icon::Clock => "◷",
            Icon::Bolt => "↯",
            Icon::File => "▤",
            Icon::FilePlus => "+",
            Icon::Branch => "⎇",
            Icon::Play => "▶",
            Icon::Gear => "⚙",
            Icon::Map => "▦",
            Icon::Help => "?",
            Icon::Info => "i",
            Icon::Send => "➤",
            Icon::Bot => "◉",
            Icon::Callback => "↺",
            Icon::Calendar => "◷",
            Icon::Terminal => "›",
            Icon::Swap => "⇄",
            Icon::Lock => "■",
            Icon::Plus => "+",
        }
    }
}

/// Which theme colour a picture is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tint {
    Text,
    Muted,
    Accent,
    Info,
    Agent,
    Success,
    Error,
}

impl Tint {
    pub fn color(self, t: &Theme) -> Color {
        match self {
            Tint::Text => t.text,
            Tint::Muted => t.text_muted,
            Tint::Accent => t.accent,
            Tint::Info => t.info,
            Tint::Agent => t.agent,
            Tint::Success => t.success,
            Tint::Error => t.error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Graphic {
    /// The multitool logo, eyes open or shut.
    Logo(Eyes),
    Icon(Icon, Tint),
    /// A line of bold text, as large as its cells allow.
    Text(String, Tint),
    /// A vector picture made for its cells (a mind map or a flowchart: mindmap::svg, flowchart::svg). Its text fallback is
    /// drawn by whoever places it; `fallback` leaves the cells alone.
    Svg(String),
}

/// Where a graphic goes, in cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub rect: Rect,
    pub graphic: Graphic,
}

fn hex(c: Color) -> String {
    let [r, g, b] = rgb(c);
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn rgb(c: Color) -> [u8; 3] {
    match c {
        Color::Rgb(r, g, b) => [r, g, b],
        _ => [255, 0, 255],
    }
}

/// The logo coloured for the theme: tools in the text colour, the handle in the brand orange,
/// outline and rivets in a dark ink (text on light themes, background on dark ones).
fn logo_svg(t: &Theme, eyes: Eyes) -> String {
    let ink = if t.dark { t.background } else { t.text };
    let src = match eyes {
        Eyes::Open => LOGO_SVG.to_string(),
        Eyes::Closed => {
            let (a, b) = (LOGO_SVG.find("<!-- Eyes").expect("eyes in logo"), LOGO_SVG.find("</svg>").expect("svg end"));
            format!("{}{}{}", &LOGO_SVG[..a], EYES_CLOSED, &LOGO_SVG[b..])
        }
    };
    src.replace("#20242A", &hex(t.text)).replace("#1A1D22", &hex(ink)).replace("#F5A623", &hex(t.brand))
}

/// SVG options with the fonts compiled into the binary (no system fonts: the same text on every
/// OS, journal#180), so `<text>` in a picture (mind-map labels) is drawn.
fn svg_options() -> &'static usvg::Options<'static> {
    static OPTIONS: std::sync::OnceLock<usvg::Options<'static>> = std::sync::OnceLock::new();
    OPTIONS.get_or_init(|| {
        let mut o = usvg::Options { font_family: "DejaVu Sans Mono".into(), ..usvg::Options::default() };
        let db = o.fontdb_mut();
        for font in [
            &include_bytes!("../fonts/DejaVuSansMono.ttf")[..],
            &include_bytes!("../fonts/DejaVuSansMono-Bold.ttf")[..],
            &include_bytes!("../fonts/DejaVuSans.ttf")[..],
        ] {
            db.load_font_data(font.to_vec());
        }
        o
    })
}

fn render_svg(src: &str, width: u32, height: u32, inset: f32) -> RgbaImage {
    let tree = usvg::Tree::from_str(src, svg_options()).expect("embedded SVG parses");
    let size = tree.size();
    let (w, h) = (width as f32 * inset, height as f32 * inset);
    let scale = (w / size.width()).min(h / size.height());
    let dx = (width as f32 - size.width() * scale) / 2.0;
    let dy = (height as f32 - size.height() * scale) / 2.0;
    let mut pixmap = tiny_skia::Pixmap::new(width.max(1), height.max(1)).expect("non-zero pixmap");
    resvg::render(&tree, tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy), &mut pixmap.as_mut());
    // tiny-skia stores premultiplied RGBA; un-premultiply for `image`.
    let mut out = RgbaImage::new(pixmap.width(), pixmap.height());
    for (px, c) in out.pixels_mut().zip(pixmap.pixels()) {
        let c = c.demultiply();
        *px = Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    out
}

/// Bold text, letters about 80% of the height, centred; shrunk to fit the width.
fn render_text(text: &str, color: Color, width: u32, height: u32) -> RgbaImage {
    let font = Font::from_bytes(BOLD, FontSettings::default()).expect("embedded font parses");
    let advance = |px: f32| text.chars().map(|c| font.metrics(c, px).advance_width).sum::<f32>();
    let mut px = height as f32 * 0.82;
    if advance(px) > width as f32 {
        px *= width as f32 / advance(px);
    }
    let (ascent, descent) = font
        .horizontal_line_metrics(px)
        .map(|m| (m.ascent, -m.descent))
        .unwrap_or((px * 0.8, px * 0.2));
    let baseline = ((height as f32 - (ascent + descent)) / 2.0 + ascent).round() as i32;
    let mut x = (width as f32 - advance(px)) / 2.0;
    let [r, g, b] = rgb(color);
    let mut out = RgbaImage::new(width.max(1), height.max(1));
    for c in text.chars() {
        let (m, bitmap) = font.rasterize(c, px);
        let gx = x.round() as i32 + m.xmin;
        let gy = baseline - m.height as i32 - m.ymin;
        for (i, a) in bitmap.iter().enumerate() {
            let (qx, qy) = (gx + (i % m.width.max(1)) as i32, gy + (i / m.width.max(1)) as i32);
            if *a > 0 && qx >= 0 && qy >= 0 && (qx as u32) < out.width() && (qy as u32) < out.height() {
                out.put_pixel(qx as u32, qy as u32, Rgba([r, g, b, *a]));
            }
        }
        x += m.advance_width;
    }
    out
}

/// Renders the graphic to exactly `width` x `height` pixels, transparent around it.
pub fn rasterize(g: &Graphic, t: &Theme, width: u32, height: u32) -> RgbaImage {
    match g {
        Graphic::Logo(eyes) => render_svg(&logo_svg(t, *eyes), width, height, 1.0),
        // Icons keep a margin so they sit inside their cells like a glyph.
        Graphic::Icon(i, tint) => render_svg(&i.svg().replace("#000000", &hex(tint.color(t))), width, height, 0.78),
        Graphic::Text(s, tint) => render_text(s, tint.color(t), width, height),
        Graphic::Svg(src) => render_svg(src, width, height, 1.0),
    }
}

/// The logo drawn by hand as pixel art for terminals without graphics: 50 x 8 pixels, two per
/// cell (half blocks), so 50 x 4 cells. T tool, O handle, H highlight, X rivet hole, . empty.
/// Regular on purpose: three equal 2-px tines, a symmetric rounded handle in the middle, identical
/// saw teeth; fork and saw are both 11 x 8 px, so the tool is centred on its handle and both
/// ends span the same height.
pub const LOGO_ART: [&str; 8] = [
    "TTTTTTTTT...OOOOOOOOOOOOOOOOOOOOOOOOOO....T..T..T.",
    "TTTTTTTTT..OOOHHHHHHHHHHHHHHHHHHHHHHOOO...TT.TT.TT",
    ".......TTTTOOOOOOOOOOOOOOOOOOOOOOOOOOOOTTTTTTTTTTT",
    "TTTTTTTTTTTOOOWXOOOOOOOOOOOOOOOOOOWXOOOTTTTTTTTTTT",
    "TTTTTTTTTTTOOOXXOOOOOOOOOOOOOOOOOOXXOOOTTTTTTTTTTT",
    ".......TTTTOOOOOOOOOOOOOOOOOOOOOOOOOOOOTTTTTTTTTTT",
    "TTTTTTTTT..OOOOOOOOOOOOOOOOOOOOOOOOOOOO..TTTTTTTTT",
    "TTTTTTTTT...OOOOOOOOOOOOOOOOOOOOOOOOOO...TTTTTTTT.",
];

/// `LOGO_ART` with the eyes shut: only the lower lid line is left.
pub const LOGO_ART_CLOSED: [&str; 8] = [
    "TTTTTTTTT...OOOOOOOOOOOOOOOOOOOOOOOOOO....T..T..T.",
    "TTTTTTTTT..OOOHHHHHHHHHHHHHHHHHHHHHHOOO...TT.TT.TT",
    ".......TTTTOOOOOOOOOOOOOOOOOOOOOOOOOOOOTTTTTTTTTTT",
    "TTTTTTTTTTTOOOOOOOOOOOOOOOOOOOOOOOOOOOOTTTTTTTTTTT",
    "TTTTTTTTTTTOOOXXOOOOOOOOOOOOOOOOOOXXOOOTTTTTTTTTTT",
    ".......TTTTOOOOOOOOOOOOOOOOOOOOOOOOOOOOTTTTTTTTTTT",
    "TTTTTTTTT..OOOOOOOOOOOOOOOOOOOOOOOOOOOO..TTTTTTTTT",
    "TTTTTTTTT...OOOOOOOOOOOOOOOOOOOOOOOOOO...TTTTTTTT.",
];

/// Whether the multitool's eyes (the handle's two rivets) are open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Eyes {
    #[default]
    Open,
    Closed,
}

/// The blinks played on launch, as (start, end) in ms since start: a quick double blink.
pub const BLINKS: [(u64, u64); 2] = [(700, 840), (1000, 1140)];

/// The eyes at `ms` after launch, and when they next change (None: they stay open).
pub fn eyes_at(ms: u64) -> (Eyes, Option<u64>) {
    for (a, b) in BLINKS {
        if ms < a {
            return (Eyes::Open, Some(a));
        }
        if ms < b {
            return (Eyes::Closed, Some(b));
        }
    }
    (Eyes::Open, None)
}

fn art_colour(t: &Theme, c: u8) -> Option<Color> {
    match c {
        b'T' => Some(t.text),
        b'O' => Some(t.brand),
        b'H' => Some(Color::Rgb(0xFF, 0xE3, 0xB0)),
        b'W' => Some(Color::Rgb(0xFF, 0xFF, 0xFF)),
        b'X' => Some(if t.dark { t.background } else { t.text }),
        _ => None,
    }
}

/// Draws half-block pixel art (1 x 2 pixels per cell). A cell takes the colours of its two pixels
/// as fg and bg; empty pixels and solid cells keep `bg`, so a snapshot reads the screen behind.
fn pixel_art(buf: &mut Buffer, x: u16, y: u16, art: &[&str], t: &Theme, bg: Color) {
    for row in 0..art.len() / 2 {
        let (up, down) = (art[row * 2].as_bytes(), art[row * 2 + 1].as_bytes());
        for col in 0..up.len() {
            let (a, b) = (art_colour(t, up[col]), art_colour(t, down[col]));
            let (sym, fg, cell_bg) = match (a, b) {
                (None, None) => (" ", bg, bg),
                (Some(a), None) => ("▀", a, bg),
                (None, Some(b)) => ("▄", b, bg),
                (Some(a), Some(b)) if a == b => ("█", a, bg),
                (Some(a), Some(b)) => ("▀", a, b),
            };
            let pos = (x + col as u16, y + row as u16);
            if buf.area.contains(pos.into()) {
                buf[pos].set_symbol(sym).set_fg(fg).set_bg(cell_bg);
            }
        }
    }
}

/// Draws `LOGO_ART` at `(x, y)`.
fn logo_art(buf: &mut Buffer, x: u16, y: u16, eyes: Eyes, t: &Theme, bg: Color) {
    let art = if eyes == Eyes::Open { &LOGO_ART } else { &LOGO_ART_CLOSED };
    pixel_art(buf, x, y, art, t, bg);
}

/// The text fallback written into a placement's cells, for terminals without graphics: an
/// icon becomes its glyph, text becomes bold text on the middle row, the logo becomes its text
/// LOGO_ART in half blocks where 50 x 4 cells are free, and nothing for a smaller logo. Never pixel art computed
/// from a picture: that showed seams and turned text into noise (operator's GNOME Terminal
/// screenshots, 2026-10-31).
pub fn fallback(buf: &mut Buffer, p: &Placement, t: &Theme) {
    let r = p.rect.intersection(buf.area);
    if r.is_empty() {
        return;
    }
    let mid = r.y + r.height.saturating_sub(1) / 2;
    match &p.graphic {
        Graphic::Icon(i, tint) => {
            let y = r.y + (r.height.saturating_sub(1)) / 2;
            let x = r.x + r.width.saturating_sub(1) / 2;
            buf[(x, y)].set_symbol(i.fallback()).set_fg(tint.color(t));
        }
        Graphic::Text(s, tint) => {
            let x = r.x + r.width.saturating_sub(s.chars().count() as u16) / 2;
            let style = ratatui::style::Style::default().fg(tint.color(t)).add_modifier(ratatui::style::Modifier::BOLD);
            buf.set_stringn(x, mid, s, r.width as usize, style);
        }
        Graphic::Logo(eyes) if r.width >= LOGO_ART[0].len() as u16 && r.height >= 4 => {
            let bg = match buf[(r.x, r.y)].bg {
                Color::Reset => t.background,
                c => c,
            };
            let w = LOGO_ART[0].len() as u16;
            logo_art(buf, r.x + (r.width - w) / 2, r.y + (r.height - 4) / 2, *eyes, t, bg);
        }
        // Too small for pixel art to look like the tool (operator, 2026-11-01): no fallback;
        // the header leaves the logo out when pictures are off (AppState.pictures).
        Graphic::Logo(_) => {}
        Graphic::Svg(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window's flowchart cards as pictures, before and after a change of their look (CON-211):
    /// `FLOW_SAMPLE_DIR=/dir cargo test -p harness-frontend-tui --lib images::tests::flow_samples -- --ignored`
    #[test]
    #[ignore]
    fn flow_samples() {
        let dir = std::path::PathBuf::from(std::env::var("FLOW_SAMPLE_DIR").expect("FLOW_SAMPLE_DIR"));
        let charts = [("gallery", crate::debug::sample_flow_gallery()), ("down", crate::debug::sample_flowchart_down())];
        for theme in ["dark", "light", "paper"] {
            let t = Theme::builtin(theme).unwrap();
            for (name, chart) in &charts {
                let (cols, rows) = (150u16, 44u16);
                let src = crate::flowchart::svg(chart, &t, cols, rows, (0, 0));
                let (w, h) = ((cols as f32 * crate::maps::CW) as u32, (rows as f32 * crate::maps::CH) as u32);
                let mut img = RgbaImage::from_pixel(w, h, Rgba(match t.background { Color::Rgb(r, g, b) => [r, g, b, 255], _ => [0, 0, 0, 255] }));
                image::imageops::overlay(&mut img, &render_svg(&src, w, h, 1.0), 0, 0);
                // Opaque after the background, so already premultiplied as tiny-skia wants.
                let png = tiny_skia::Pixmap::from_vec(img.into_raw(), tiny_skia::IntSize::from_wh(w, h).unwrap()).unwrap().encode_png().unwrap();
                std::fs::write(dir.join(format!("cli-{name}-{theme}.png")), png).unwrap();
            }
        }
    }

    #[test]
    fn the_logo_blinks_twice_on_launch_then_stays_open() {
        assert_eq!(eyes_at(0), (Eyes::Open, Some(700)));
        assert_eq!(eyes_at(750), (Eyes::Closed, Some(840)));
        assert_eq!(eyes_at(900), (Eyes::Open, Some(1000)));
        assert_eq!(eyes_at(1100), (Eyes::Closed, Some(1140)));
        assert_eq!(eyes_at(5000), (Eyes::Open, None));
    }

    #[test]
    fn every_logo_art_cell_needs_at_most_two_colours() {
        let t = Theme::builtin("dark").unwrap();
        for (art, pw, ph) in [(&LOGO_ART[..], 1, 2), (&LOGO_ART_CLOSED[..], 1, 2)] {
            for row in 0..art.len() / ph {
                for col in 0..art[0].len() / pw {
                    let mut c: Vec<Option<Color>> = Vec::new();
                    for dy in 0..ph {
                        for dx in 0..pw {
                            let v = art_colour(&t, art[row * ph + dy].as_bytes()[col * pw + dx]);
                            if !c.contains(&v) {
                                c.push(v);
                            }
                        }
                    }
                    assert!(c.len() <= 2, "cell {col},{row} has {} colours", c.len());
                }
            }
        }
    }

    #[test]
    fn logo_rasterizes_with_the_brand_handle() {
        let t = Theme::builtin("dark").unwrap();
        let img = rasterize(&Graphic::Logo(Eyes::Open), &t, 320, 88);
        let brand = img.pixels().filter(|p| p[3] == 255 && p[0] == 0xF5 && p[1] == 0xA6 && p[2] == 0x23).count();
        assert!(brand > 500, "brand-orange handle pixels: {brand}");
    }

    #[test]
    fn every_icon_rasterizes() {
        let t = Theme::builtin("light").unwrap();
        for i in [
            Icon::Clock, Icon::Bolt, Icon::File, Icon::FilePlus, Icon::Branch, Icon::Play, Icon::Gear, Icon::Map, Icon::Help, Icon::Info,
            Icon::Send, Icon::Bot, Icon::Callback, Icon::Calendar, Icon::Terminal, Icon::Swap, Icon::Lock, Icon::Plus,
        ] {
            let img = rasterize(&Graphic::Icon(i, Tint::Text), &t, 24, 26);
            assert!(img.pixels().any(|p| p[3] > 200), "{i:?} drew nothing");
        }
    }

    #[test]
    fn big_text_rasterizes() {
        let t = Theme::builtin("dark").unwrap();
        let img = rasterize(&Graphic::Text("harness-multitool".into(), Tint::Text), &t, 480, 52);
        assert!(img.pixels().filter(|p| p[3] > 200).count() > 2000);
    }
}
